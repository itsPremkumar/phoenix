# Phoenix bug tracker

Living record of defects and plan findings. Severity: S1 blocks correctness/data, S2 materially
misleads or degrades, S3 hygiene. Statuses: NOT_STARTED, ANALYZING, IMPLEMENTING, TESTING, FAILED,
BLOCKED, FIXED_PENDING_VERIFICATION, VERIFIED, COMPLETED.

## Plan findings (PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md)

| ID | Prio | Status | Evidence / disposition |
|---|---|---|---|
| F01 | P0 | NOT_STARTED | Runner parity inventory done (20 sites; 12 bug candidates). Implementation pending Phase 1. |
| F02 | P0 | ANALYZING | Trace confirmed: executor ignores admitted `plan_version`; trigger path hard-codes 1 and skips dispatch. Brief staged. |
| F03 | P0 | IMPLEMENTING | Lane active: typed revision-bound approval, separate persistence, fenced completion. |
| F04 | P0 | FIXED_PENDING_VERIFICATION | Committed `6349b39e` + F04b `ad20d009`: resync marker on lag/reconnect, monotonic cursor guard, strict versionstamp parsing, in-memory poison quarantine, replay-safe company-doc indexing; bounded `catch_up`/`recover_and_catch_up` with `CatchUpBudget`, `DeliveryState`, `CatchUpMetrics`/`metric_names`, typed-retention-gap full-pass recovery (company documents via `reindex_all_company_documents`), memory worker `catch_up`. Gates: storage-live 26 passed / 0 failed; company-doc changefeed 2 passed / 0 failed; clippy `phoenix-storage-live` exit 0 (company-repos has 4 pre-existing findings outside the lane), checks exit 0. Remaining: durable quarantine + effect ledger (migration ledger), metrics forwarding into `phoenix_observability::Metrics`, memory consumer full pass, graph-worker decision, serve.rs memory `catch_up` handoff, exact backlog count not exposed. |
| F05 | P1 | FIXED_PENDING_VERIFICATION | Committed `c24aa6e8`: `ApiPlugin::health_check` derives from real route assembly (origin report, collision registry, active dependency closure) instead of unconditional `Ok`; new `route_origin` module; unknown assembly is explicitly degraded. Gates: `cargo check --all-targets` exit 0; route_origin 5/5; plugin 7/7; seam 2/2. Open: per-route method+path collision detection limited by axum's lack of a route table; `serve.rs` does not register `ApiPlugin`; moving domain handlers behind plugin contracts is the next slice. |
| F06 | P1 | FIXED_PENDING_VERIFICATION | README 4.0.1 -> 4.1.0 corrected at :9, :159, :253. |
| F07 | P0 | FIXED_PENDING_VERIFICATION | Committed `bf1eec49`: `CompanyWorkBoard` in the workspace plugin performs create/move as one card-row write; Kanban gained a CAS save + `move_card_checked`; host `/work` routes delegate with `expected_updated_at`. Gates: capability 9/9 (isolated store), host 3/3, Kanban 38/39 (1 pre-existing). Open: no live-gateway `/work` run; goal_id bookkeeping removed (`result.task.goal_id` now ""), card `max_attempts` default 3 -> 1, items surface on the company board; pre-existing provision() suites red and clippy baseline debt in company-core. |
| F08 | P1 | FIXED_PENDING_VERIFICATION | Committed `6f5bcbad`: frontend aggregate adapters consume canonical plugin card identity/version/metadata; kanban handlers and CompanyWorkBoard expose the same projection fields; new equivalence suite. Gates: workspace work 10/10 (isolated), kanban 41 pass / 1 pre-existing fail, frontend unit 3986/3987 (same pre-existing sse pin), typecheck clean, checks/clippy exit 0. Open: old aggregate retained as read-only fallback; its removal needs parity-board migration, caller search and deletion-gate drill. |
| F09 | P0 | FIXED_PENDING_VERIFICATION | Committed `3fcc5e53`: one durable occurrence claim (receipt + deterministic run id + run row), lease renew/recover, terminal outcome separate from delivery. Gates (isolated store): work-repos automation 6/6, automations service 35/35, scheduler 127/127, `cargo check` 0. Open: dedicated lease schema migration (lead decision), separate attempt history, delivery transport seam, legacy receipt primitives, facade automation.rs held with F02. |
| F10 | P1 | FIXED_PENDING_VERIFICATION | Committed `72e82c45`: fenced atomic claim with lease reclaim + parent cancellation, fleet status from scoped durable data, batch claim contracts. Gates (isolated store): claim 5/5, fleet 6/6, clippy 0; full orchestrator 181 passed / 3 pre-existing failures. Open: serve.rs fleet batch-repository handoff; API/CLI adoption of typed ClaimFence/ClaimError. |
| F11 | P0 | FIXED_PENDING_VERIFICATION | Committed `63eb0dbf`: owner/workspace-scoped repository authority for inbox/dedup/approvals/snoozes/outcomes (memory map demoted to cache), plugin-tick signal processing with sweep as reconciliation, typed 503 readiness gating of mutation routes, no fixed default board. Gates: phoenix-proactive 152 unit + 1 real-store integration passed; clippy clean. Open: serve.rs handoff applied but not build-verified; watch_board_ids must be configured for blocked-card harvesting. |
| F12 | P0 | IMPLEMENTING | Lane active: authenticated reviewer identity, CAS promotion, audit record. |
| F13 | P0 | FIXED_PENDING_VERIFICATION | Review REQUEST-CHANGES round repaired: in-process atomic claim, ownership-checked claim release, authorized ownerless-room stream fallback, positive-control stream test, one shared ledger key + uuid-v5 reply id, caller extractor. Gates: group_isolation_integration 2 passed (isolated store); messages 3 unit + admission 1 + owner-scoping 1; checks exit 0; clippy exit 0 on touched packages; clippy micro-fixes committed `f6d3c84f`. Open: serve.rs handoff (`reports/F-serve-handoff.txt`) pending lane A ownership. |
| F14 | P0 | IMPLEMENTING | Lane active: aliases behind authenticated policy, config-admin grant, live coordinator. |
| F15 | P0 | FIXED_PENDING_VERIFICATION | Implemented: repository-backed governance e-stop (authenticated engage/release), agent admission blocks global + owner stops, apex estop reads persisted stop, plugin state Surreal-backed everywhere with no silent file fallback. Gates: governance 6/6, plugin-registry 15/15. Open: 5 of 6 estop_authority tests blocked by a pre-existing thread.created_at schema regression (owner fix needed), serve.rs handoff applied but not build-verified; test target not committed while red. |
| F16 | P1 | FIXED_PENDING_VERIFICATION | F16a committed `868b99ea`; F16b committed `ad20d009` + deterministic cancel test (`gate` stays released only after run cancel observed): `AgentRunner::start_api_run_with_events` uses the shared admission path, streams durable run-journal events over SSE with `Last-Event-ID: <run_id>:<n>` replay, disconnect only detaches observation, explicit cancel is retried on run-event conflicts, automation job/preflight resolve the requested model and record it on the attempt. Gates: checks `phoenix-api`/`phoenix-cli` exit 0; `admitted_sse` 3 passed / 0 failed (224.26s, final test code); automation model test 1 passed / 0 failed (94.06s). Open concerns: run-event sequence is read-then-create (non-atomic; retries mitigate), `Idempotency-Key` not honoured on SSE POST, `/threads/{id}/runs/{runId}/join` still returns run JSON not SSE, cancel racing model return can end `completed`, clippy not run; F16a open: wire `verify_adapter` into `ModelRouter::new`/activation. |
| F17 | P1 | FIXED_PENDING_VERIFICATION | Committed `3c25ee07`: typed per-part collaboration outcomes (crew/settings), 409 stale-version conflict before any write, no discarded write errors; frontend execution modes derive from backend settings (absent hidden, unreported shown) with effective choice and limits. Gates: execution lib 18/18; typecheck exit 0; frontend 3989 passed / 4 pre-existing route pins; check:dist 0. Open: collaboration project-row storage table + migration, backend execution-mode settings route, storage CAS for version checks. |
| F18 | P0 | VERIFIED | Harness imports repaired; 22 Playwright tests discovered; bun verify green. Full browser run still blocked on verification binary + isolated DB. |
| F19 | P1 | FIXED_PENDING_VERIFICATION | Committed `6d830a2f`: gateway adopted only after an identity check (version + endpoint; instance id recorded as follow-up), typed redacted diagnostics for mismatch/absent/timeout/spawn, and ownership tracking so an independently started gateway is preserved while a spawned one is managed. Gates: src-tauri lib 23/23; check exit 0; clippy exit 0 (pre-existing warnings only). Open: installed-app manual exercise BLOCKED without a packaged build; Windows graceful drain is best-effort. |
| F20 | P1 | FIXED_PENDING_VERIFICATION | Committed `6a668622`: deep probes use the CLI credential path and mutating probes require `--allow-mutating-probes` with per-probe passed/failed/skipped reasons; model reload reads back the effective generation before claiming applied and distinguishes validated/accepted/rejected/applied-live. Gates: capabilities 7/7; 10 new reload/credential tests pass (models 17 pass / 14 pre-existing stale-fixture failures); `cargo check -p phoenix-cli` and `--no-default-features` exit 0; clippy no new warnings. Open: admitted-run corroboration on staging; docs flag update. |

## Inventory defects (from the Phase 0 refresh)

| ID | Sev | Status | Defect |
|---|---|---|---|
| D-01 | S2 | OPEN | Checked-in endpoint manifest stale (1578 vs 1592 at HEAD). Regenerate after lanes integrate. |
| D-02 | - | TRIAGED | Duplicate GET /api/live key is test-only (matches DUP-31). |
| D-03 | S2 | OPEN | Six machine QA reports predate HEAD; needs built verification binary + gateway + DB. |
| D-04 | S3 | FIXED | docs/STATUS.md regenerated at `3268f55b`. |
| D-05 | S3 | FIXED_PENDING_VERIFICATION | README SurrealDB pin (same as F06). |
| D-06 | S3 | ACCEPTED | 12 plugin registration sites under time-boxed waivers (expire 2027-06-30). |
| D-07 | S3 | ACCEPTED | 4 statically unresolvable endpoint registrations. |
| D-08 | S2 | OPEN (backlog) | 10 mirrored test files are dead code; triage recorded. |
| D-09 | S3 | ACCEPTED | Plugin identity ambiguous by id alone; use definition site. |
| D-10 | S3 | ACCEPTED | Generated artifacts name the legacy root shim path (documented). |

## New defects from Phase 0 verification (migration/restart drill)

| ID | Sev | Status | Defect |
|---|---|---|---|
| N-01 | S1 | FIXED_PENDING_VERIFICATION | Migration `0117_reapply_deferred_schema_ddl` reissues the idempotent DDL of the three mixed DDL+UPDATE groups (`0004_core` thread/mcp_task, `0016_artifact` 21 tables); registered after 0116 with count/order pins. Evidence: `.superpowers/sdd/phoenix-advanced-plan/reports/W-n01-migrations-report.md` (schema tests 38/38, isolated 5 migration tests + estop_authority 6/6 passed). |
| N-02 | S2 | FIXED_PENDING_VERIFICATION | `read_applied_migrations` checks `table_names()` before reading `schema_version`, so `db status`/`db migrate` work on an empty database and stay read-only; genuine query errors still propagate. Evidence: W-n01-migrations-report.md (5 new engine tests + malformed-ledger test). |
| N-03 | S1 | FIXED_PENDING_VERIFICATION | `is_resumable_root_chat`/`is_resumable_subagent` implemented on the typed `RunRepository` (shared predicate with startup recovery; subagent runs now recover to `paused` too) and delegated by the facade. Gates: `run_recovery` storage target 2/2 (isolated store); `phoenix-agent --lib interrupted_` 5/5 (root resume, subagent resume with bot identity, concurrent double-resume executes exactly once, dropped-stream cancel, interrupted side effect not replayed across a real client restart). Live gateway route check remains unrun (running gateway predates the fix). |

## Real-bug candidates from the F01 parity inventory (to verify before fixing)

1. Automation job model/tools/owner persisted but never applied at execution.
2. Cron worker passes `job.owner_id` as thread cwd; ignores model; cancellation token unused.
3. Missing usage recording in CLI automation, harness and evolution evaluation.
4. ACP cancellation is a no-op; permission_request never called.
5. App-server dynamic tools registered but never exposed; interrupt bypasses runner cancellation.
6. `run_admission` is per-runner, not host-wide, and `execute_turn_stream` does not acquire it.
7. Bot specialization forked in the subagent worker instead of `specialize_for_bot`.
8. Workflow tool nodes bypass the agent gate stack; agent nodes run unscoped.
9. Channel turns are unscoped and bot-blind.
10. Autopilot ignores goal ownership; background paths keep `Origin::LoopRun`.
11. `AgentLoop` boundary not reachable from the API host; unscoped turn request lacks owner/bot/model fields.
12. Superagent acceptance checks execute outside the loop.
