# Phoenix critical hardening plan (2026-11-30)

> **Point-in-time document (2026-11-30).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: **PROPOSED PLAN — not executed**. Nothing in this document is a claim that a fix is live.

## 1. Intent and why

The user's standing goal is a fully working, production-ready, best-in-class open-source AI agent. Four read-only audit subagents plus live browser/runtime work have produced a concrete list of real defects: cross-tenant data leaks, a viewer able to wipe memory, persist-first violations that can silently lose writes, cron DST bugs that re-run jobs, cost accounting that can report $0 for paid calls, and a build broken by unverified "junk" commits. The purpose of this plan is to convert those findings into small, individually verified units of work with explicit gates and evidence — not to declare success early.

## 2. Verified current state (evidence, not claims)

- Runtime: gateway `/api/health` → `{"status":"ok","version":"0.1.0"}`; UI on :3000 served 200 after Vite relaunch. The installed gateway is still the **Nov-22 stale binary**; no fresh binary has been built/swapped, so none of the source fixes are live.
- Commits made this engagement:
  - `5666a5d6` `fix(ui): raise compact type and enlarge small click targets` — tsc 0, 3192/3192 unit tests, live re-audit 0 undersized targets.
  - `2bd585f9` `fix(build): repair dedup leftovers from the unverified merge commits` — `cargo check -p phoenix-config -p phoenix-cli -p phoenix-storage-continuity -p phoenix-memory-retrieval -p phoenix-api-parity-peer-ext -p phoenix-api-parity-completion -j 1 --keep-going` → `Finished in 24m09s`, 0 errors.
- Uncommitted and **not yet gated**: `restore_export` delegation, `thread_bot` typed repository method, new DB-free tests, and root `AGENTS.md` (no-embedded-DB rule). A `--all-targets` check for those crates was started and is still running; no verdict yet.
- Environment constraints: 5.9 GB RAM, one cargo at a time (`-j 1`), a second session continuously runs workspace clippy/check, disk was full once (freed 7.5 GB of build cache), background watchers are reaped. Browser screenshots are unreliable; programmatic audit was used.

## 3. Constraints (binding)

- `AGENTS.md` (root, now active): **no embedded database engine** — no `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://`, or local-file datastore endpoints in production or tests. Tests must use an isolated namespace on the real SurrealDB service or be pure logic. (An earlier `mem://` change to `phoenix-surreal-engine/src/config.rs` must be reverted to comply.)
- Never weaken or delete tests/gates; update stale premises to canonical behavior and say so.
- No gate removal without signed delete-gate evidence; no plugin-surface removal without a `docs/PLUGIN_MIGRATIONS.md` row.
- Compile-gate before every commit; commit per logical unit with imperative messages; stage only our files; no push.
- One cargo at a time, `-j 1`, detached via file-based launchers; never kill the other session's cargo.

## 4. Approaches considered

1. **One giant "fix everything" batch** — rejected: with a 1–2 h compile gate and concurrent edits, a failed gate cannot be attributed to a specific change; high risk of unverified bundles.
2. **Severity-first phased batches, each with its own gate and commit** — **recommended**: smallest safe units first (tenant isolation, then data durability, then logic, then runtime supervision), each with targeted tests and a recorded command/output. Slower wall-clock, but every commit has evidence.
3. **Stop after the compile fixes** — rejected: leaves proven cross-tenant leaks and silent data loss in a "production-ready" claim.

Chosen: **approach 2**. All work is sequential per batch; no parallel source edits.

## 5. Findings inventory (all read-only audit results, verified against source by me unless noted)

### S0 — Security / tenant isolation (highest severity)
| # | Finding | Location | Root cause | Planned fix |
|---|---|---|---|---|
| S0-1 | `GET /api/automations/runs` returns all tenants' runs (incl. `output`/`error`) | `phoenix-api-integrations/src/automations.rs:274-282,335-346`; `phoenix-storage-work-repos/.../automation.rs:389-398`; `ownership.rs:65-68` | Handler takes no `Principal`; query has no owner filter; middleware cannot guard a collection path | Add `Principal` to handler; owner-scoped `list_automation_runs_recent_for_owner`; return empty/404 outside scope |
| S0-2 | Percent-encoded IDs bypass ownership check | `phoenix-api/src/lib.rs:1309-1313`; `ownership.rs:30-74,85-105`; `automations.rs:187-249` | Guard checks raw path; Axum `Path` decodes; `Ownership::Missing` → allowed | Decode path before `ownership_target()`; deny NotFound for guarded paths; scope repo handlers by principal |
| S0-3 | Static service token bypasses all ownership | `ownership.rs:93-95`; `auth.rs:230-233,283-291` | `can_own_resources()==false` → early `Allowed` | Remove blanket bypass; gate installation access on explicit capability; always call `check_ownership` |
| S0-4 | `DELETE /api/memory` lets a viewer wipe memories | `phoenix-api-cognitive/.../memory.rs:19,1319-1343`; `lib.rs:322-338,6167-6180` | Only auth/availability middleware, no permission check | Add `require_permission(..., Resource::Memories, Action::Delete)` to destructive memory handlers |
| S0-5 | Brain file/proposal mutations unguarded, installation-wide | `phoenix-api-cognitive/.../brain.rs:15-31,140-150,314-345` | No `Principal`, no permission check | Add principal + `require_permission` (Write for files, Admin for proposal decisions) |
| S0-6 | Brain proposal decisions return 409 + raw errors | `brain.rs:328-345`; `artifacts.rs:450-456` | Hard-coded CONFLICT and `error.to_string()` | Map NotFound→404, Invalid→400, other→500; use `public_message()` |
| S0-7 | Worktree assign/set_status lack owner predicate | `worktree.rs:155-191` | `UPDATE type::record(...)` without `AND owner_id = $owner` | Bind owner, add WHERE, return not-found on zero rows |
| S0-8 | Automation update/delete can take over/delete another tenant's row | `automation.rs:279-302` | `UPDATE $id CONTENT $record` / `DELETE $id` without owner predicate; `$record` carries caller owner | Bind owner, add WHERE, force stored owner to repository owner |

Suspicious, not confirmed: PATs surviving password change; installation-wide war rooms; session messaging RBAC; public peer card inventory; bot/swarm sub-resource guard gaps. Handle only after S0 is green.

### S1 — Data integrity / durability (high)
| # | Finding | Location | Planned fix |
|---|---|---|---|
| D-1 | Idempotency commit marked committed in memory before durable write succeeds | `idempotency.rs:217-224`; `recovery.rs:59-69` | Clone, persist, then mutate map; prefer `check_durable()` in recovery |
| D-2 | Restore activation and compatibility wrapper discard row-count attestation | `backup/mod.rs:835,545-551,225-229` | Refuse activation unless `Verified` (or explicit operator override); return attestation from wrapper |
| D-3 | `PHOENIX_LEGACY_SCHEMA_INIT=1` bypasses all checksum/version verification | `connection/mod.rs:459-466,499-503` | Refuse legacy init when any schema_version row exists, or always verify/record |
| D-4 | Unguarded JSON decode in migration 0016 can block all later migrations | `config/migrations/0016_artifact.surql:273` | Guard decode (`is_valid`/`TRY`) or move backfill to code-side path |
| D-5 | Journal `append()` fabricates a durable-looking entry after failed write | `journal.rs:181-201` | Remove fallback or tag `persisted: false` and exclude from reads/recovery |
| D-6 | Checkpoint HTTP endpoint returns saved even when write failed | `router.rs:86-92`; `checkpoint.rs:348-352` | Use `try_save_checkpoint()`; map Err→500 |
| D-7 | Corrupted JSON fields silently defaulted then written back | `routing_repository.rs:33-38`, `proactive_repository.rs:*`, `goal_repository.rs:24`, `memory.rs:2526` | Return typed storage error on decode failure |
| D-8 | Backup row counts captured before export without freezing writes | `backup/mod.rs:274-283` | Derive counts from exported snapshot or hold exclusive lock across count+export |
| D-9 | Unusual table names skipped from row-count attestation | `backup/mod.rs:166-175,231-249` | Fail backup on uncountable table or reject restore with unlisted tables |
| D-10 | `resolve_handoff` reassigns owner via SET, not WHERE | `repair_repository.rs:183-198` | If claim is intended: `AND (owner_id = NONE OR owner_id = $owner)`; else scope and stop rewriting |

### S2 — Logic / cost / scheduling (medium-high)
| # | Finding | Location | Planned fix |
|---|---|---|---|
| L-1 | DST fall-back picks earlier occurrence → next_run_at in the past, duplicate runs | `cron/mod.rs:204-235,310-315`; `scheduler.rs:177-187` | Pick the first occurrence strictly after `after`; require candidate > after |
| L-2 | Legacy cost catalog prices every model at $0 (source file deleted during migration) | `cost.rs:35-42,65-77,104-110,195-200` | **Decision needed**: restore a real catalog authority or return unknown (`None`) instead of fabricated zero; update stale tests explicitly |
| L-3 | Evolution budget uses estimated before reported cost and treats unknown as $0 | `pipeline.rs:182-189,451-455` | Use `Usage::cost_usd()`; fail closed on indeterminate |
| L-4 | `Usage::accumulate` drops mixed reported/estimated cost | `model.rs:238-250` | Merge through `cost_usd()` into one field with explicit precedence |
| L-5 | Output-token clamp skipped when context is full | `stream.rs:69-88` | Clamp whenever `requested > available` incl. `available == 0`; update the stale test that pins the wrong behavior |
| L-6 | Tier prices not validated for NaN/Inf or cache rates | `validate.rs:501-511` | Validate all four tier rates with finite && >= 0 |

### S3 — Runtime / supervision (medium-high)
| # | Finding | Location | Planned fix |
|---|---|---|---|
| R-1 | 8+ long-lived workers detached and not joined at shutdown (DB torn down under live writes) | `serve.rs:912,914,923,955,966,1221,1385,2275,2425,2480,2599,2689,2736` vs `:1584-1631` | Return JoinHandles from spawn helpers, await all under bounded timeout before shutdown |
| R-2 | Cron re-arms next_run_at before run; failed occurrence silently lost | `scheduler.rs:177-199` | Re-arm after durable outcome or record failure in all error paths |
| R-3 | Cron timeout token created but never given to the operation | `scheduler.rs:201-214` | Use cancellable execute variant; cancel + join children on timeout |
| R-4 | `spawn_supervised` doesn't catch panic while constructing the future | `serve.rs:1759` | `AssertUnwindSafe(|| worker()).catch_unwind()` around construction too |
| R-5 | Sidecar port reservation TOCTOU | `surreal_sidecar.rs:135,154,193-196` | Discover port from child handshake / inherit bound socket |
| R-6 | Watchdog can restart after a stop request | `service.rs:949-955,1075-1079`; `supervisor.rs:184` | Re-check stop immediately before start; refuse to clear newer stop requests |
| R-7 | Crash-loop outcome never constructed; journal text lies; restarts forever | `supervisor.rs:454-467,497-510,814-816`; `service.rs:259` | Actually halt with `CrashLoop`, or correct text and bound backoff |
| R-8 | Unbounded shutdown joins (orchestrator worker, child wait) | `orchestrator/lib.rs:1243-1264`; `supervisor/process.rs:115-140` | Timeout + abort remaining tasks; bounded `child.wait()` |

### S4 — Live facade stubs (from earlier triage)
18 stub ops are reachable from HTTP routes. Two are fixed but **not yet gated/committed** (`restore_export`, `thread_bot`). Remaining high-priority: project instructions (4 ops, needs new typed repo), swarm incidents, bot state transition, tool permissions (3 ops), memory engine ops (6 ops), `export_legacy_war_rooms`. Each gets its own typed-repo delegation, test, gate, and commit. Dormant stubs are documented as internal seams, not "fixed" by deletion.

## 6. Phase plan and exact gates

### Phase 0 — Close the in-flight unit (must be first)
1. Wait for the currently running `stub-check` gate; record verdict.
2. Revert `phoenix-surreal-engine/src/config.rs` `mem://` change to comply with `AGENTS.md`.
3. Run a small targeted re-check of `phoenix-surreal-engine` only; commit `AGENTS.md` + stub fixes with a real message (`fix(storage): restore thread_bot and thread-export restore through typed repositories`).
4. Do not claim DB round-trip evidence for the new tests — they are pure-logic tests only.

### Phase 1 — Tenant isolation and RBAC (S0-1 … S0-8)
- Unit 1a: worktree + automation owner predicates (S0-7, S0-8) — two SQL changes, repository-level owner isolation tests.
- Unit 1b: encoded-ID ownership check + deny NotFound (S0-2), with unit tests in `ownership.rs` for `%61uto_victim`.
- Unit 1c: remove service-token blanket bypass (S0-3) — requires checking legitimate installation flows; integration test with two principals.
- Unit 1d: automation runs owner scoping (S0-1).
- Unit 1e: memory/brain RBAC (S0-4, S0-5) and error mapping (S0-6).
- Gate per unit: `cargo test -p <crate> --lib` (or `cargo check --all-targets` if no test harness) + existing RBAC integration tests. Commit each unit separately.

### Phase 2 — Data durability (S1 D-1 … D-10)
- Group by crate: persistence (D-1, D-5, D-6), backup (D-2, D-8, D-9), engine/migrations (D-3, D-4), repositories (D-7, D-10).
- Each fix gets a regression test that fails before the change (persist-failure simulation, attestation refusal, migration idempotence, owner-scope test).

### Phase 3 — Logic/cost/scheduling (S2 L-1, L-3 … L-6; decide L-2)
- Add failing unit tests first: DST overlap, cost precedence, mixed accumulation, full-context clamp, NaN tier rejection.
- L-2 is a **decision point**: ask whether to restore a pricing authority or report unknown cost; never silently fabricate $0.

### Phase 4 — Runtime supervision (S3 R-1 … R-8)
- Smallest first: R-4 (catch construction panic), R-2/R-3 (cron outcome/cancellation), R-7 (crash-loop honesty), then R-1/R-8 (bounded joins and shutdown ordering), then R-5/R-6 (race windows).
- Verify with targeted tests and a real service restart (G2) — source reading is not evidence for shutdown behavior.

### Phase 5 — Remaining live stubs (S4)
- One typed-repo delegation per cluster (project instructions first), following the `list_brain_files` pattern: new typed method → facade delegate → route test proving 200 instead of 500.

### Phase 6 — Release gates and honest status
- G1 fresh binary build + swap + `phoenix doctor` (0 failed) + `phoenix capabilities --deep` (>69 pass, 0 fail).
- G2 persistence parity: write via API → restart → read back (threads, runs, memory, board, tasks).
- G3 `scripts/build-production.ps1 -Release` + package verify + `docker build -f deploy/Dockerfile.production .`.
- G4 auth-on: second principal, deny-on-mismatch probes, then restore auth-off.
- G5 `corepack pnpm test:e2e` (Playwright, isolated runtime).
- G6 migration replay on a populated copy with checksum tracker + kill-mid-upgrade recovery.
- G7 backup/restore live round-trip with row-count attestation.
- Regenerate `docs/STATUS.md` via `node scripts/production-inventory.mjs`; update `docs/HONEST_STATUS.md` with remaining debt; final report. **No push.**

## 7. Per-change protocol (non-negotiable)

1. Root cause stated in one sentence; no symptom patches.
2. Failing test written first where a harness exists; if none exists, add the smallest hermetic test.
3. One logical change per commit; no bundling unrelated fixes.
4. Gate command and output recorded verbatim in the commit message (or evidence doc).
5. Compile gate: `cargo -j 1 --keep-going`, detached via `.tmp/launch-*.ps1`, logs in `target/`, never pipe through grep for exit status.
6. Stage only our files; check `git status --porcelain` first; never amend the other session's commits.

## 8. Risks and mitigations

- **Build time / RAM / disk**: one cargo at a time, `-j 1`, detached launchers, clean `target/debug/incremental` only when disk is full, never delete source or other session work.
- **Other session**: it relaunches workspace clippy/check continuously; use one-shot lock-wait launchers and short targeted gates; never kill its cargo.
- **Concurrent source edits**: re-read files before each edit; if a gate straddles an edit, re-run clean before diagnosing.
- **Behavior changes in auth**: S0-3 and S0-2 can break legitimate service-token flows; roll out with integration tests and an explicit capability check, not a blanket deny.
- **Decision debt**: L-2 (pricing authority) and R-7 (crash-loop semantics) need an explicit product decision; do not guess.

## 9. Definition of done

Every confirmed finding is either (a) fixed with a passing test and compile gate and a committed change, or (b) explicitly listed as deferred with the reason and owner decision. `production_ready` flips only when all seven runtime gates have evidence. Until then the honest status stays false.
