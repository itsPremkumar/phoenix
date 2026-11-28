# Phoenix AI Agent — Advanced Production Remediation Plan

**Source of truth for defects:** `PRODUCTION_READINESS_AUDIT.md` (114 findings: 3 P0, 40 P1,
52 P2, 19 P3) and `FULL_WORKFLOW_MASTER_PLAN.md` (`QA-<n>` ledger).
**Branch:** `main` (committed baseline `9f9b9f5`)
**Goal:** convert Phoenix from a supervised interactive agent into a configuration-driven,
plugin-composed, duplication-free, lightweight, always-on proactive agent that survives months
without human involvement.
**Method:** dependency-ordered waves; each wave ends with a gate; no wave starts until the prior
gate is green; every fix ships with a regression test; commit only green.

> **HISTORICAL SNAPSHOT — NOT THE CURRENT STATUS SOURCE.** The W0–W8 waves below are the
> 2026-11-27 *remediation* plan; they are **not** the W0–W6 *duplication consolidation* waves in
> `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` (added by `0776992`). Current machine status is
> **`docs/STATUS.md`**, generated from `config/qa/status.json`. **§16** reconciles this plan with
> the consolidation commits; where §0–§15 disagree with §16, §16 wins.

---

## 0. Non-negotiable rules for this remediation

1. **No new hard-coded value.** Every URL, host, port, path, owner, model, version, timeout,
   token budget and confidence score comes from `config/endpoints.json`, `config/versions.json`,
   `config/owner.json`, `phoenix.toml`, `llm.yaml`, `.env`, or a CLI flag.
2. **No fake success.** Missing data is `null`/`unknown`/`501`, never `[]`, `0`, `completed`, or
   `cost_micros:0` when the truth is "not measured".
3. **No process-local coordination state** for anything that must survive a restart.
4. **Every background loop** is supervised, bounded, has a terminal/dead state, and never uses
   the global shutdown token for its own errors.
5. **Every fix = source change + regression test + evidence entry** in the audit document.
6. **No destructive test on operator data.** Use `--ephemeral`, a `qa_*` namespace, or a copied
   datastore; QA probes are prefixed `QA_PROBE_` and cleaned up.
7. **Build gate is hard:** on this 6 GB machine use `-j 1` for checks; the release link requires a
   ≥16 GB machine (G-H).

---

## 1. Dependency map (why this order)

```
Wave 0 (baseline + gates) ──► Wave 1 (P0 autonomy unblock) ──► Wave 2 (honesty + durability)
        │                            │                              │
        └──────────────► Wave 3 (hardcoding / config) ──► Wave 4 (plugins / weight)
                                                              │
                                    Wave 5 (frontend) ◄────────┤
                                                              ▼
                              Wave 6 (lifecycle / always-on) ──► Wave 7 (autonomy completeness)
                                                              │
                                                              ▼
                              Wave 8 (P2/P3 sweep) ──► G-H (build+install) ──► SOAK ──► SIGN-OFF
```

Rationale: autonomy fixes are useless if the loop is killed by a transient DB error (AUTO-02) or
frozen by a kill switch (AUTO-03); durability fixes must precede the soak; hardcoding and plugin
work must precede the rebuild so the installed binary contains the final configuration model.

---

## 2. Wave 0 — Baseline and enforcement (half day)

| Task | Action | Evidence |
|---|---|---|
| W0-1 | Snapshot the baseline: `cargo check -p phoenix-cli -j 1`, `pnpm test`, doctor, API sweep, endpoint/parity drift, health—archive outputs under `config/qa/baseline/` | baseline archive |
| W0-2 | Make `scripts/check-endpoint-drift.ps1` **blocking**: remove `-ReportOnly`/`continue-on-error` from `hardcode-check.yml`; add patterns for model ids, owner scope, versions, `itsPremkumar`, `0.0.0.0`, `:3001`, `:18181` (HC-18) | CI fails on a deliberately planted literal — **PARTIAL 2026-11-28:** large-file skip fixed, but file-wide allowlists still suppress new literals in allowlisted files; see §15 |
| W0-3 | Add a config-consistency doctor check: owner (`owner.json`) == DDL substitution tokens == runtime resolver; default model defined once; tool versions match `versions.json` | doctor reports zero drift |
| W0-4 | Define a QA namespace/owner (`qa_prod_<date>`) and `--ephemeral` lane; document cleanup | script + README |
| W0-5 | Add `test:e2e` to the release gate (FE-06) and a plugin reachability report (PA-14) | CI job list — **CORRECTED 2026-11-28:** the report scanned itself, so the gate could never fail; see §15 |

**Gate G0:** baseline archived, drift gate demonstrably fails on a planted literal (including one planted **inside an allowlisted file** — not yet true), config-consistency check green.

---

## 3. Wave 1 — P0: unblock unattended autonomy (2–3 days)

### AUTO-01 — ticket worker never executes
- **Files:** `crates/hosts/phoenix-cli/src/server/serve.rs:2068-2070`; `crates/plugins/work/phoenix-ticket-worker/src/ticket_worker/report_verification.rs:40-50`; `worker_loop.rs:159-165`.
- **Design:** implement `HostTicketReportVerifier` that reads a durable run receipt from
  `run`/`run_event` storage keyed by `(owner_id, run_id)` and verifies: run exists, terminal state,
  prompt digest matches the card's task, and the receipt carries at least one assistant step.
  Replace the always-refusing verifier in `serve.rs`. If no receipt exists, return a structured
  `unverified` result — do **not** refuse preflight and do not mark `completed`.
- **Wire:** `executor.execute()` must be called before `verifier.verify()`; card state transitions
  `claimed → running → review | failed` based on real outcome.
- **Test:** integration test with a QA card: assert executor called exactly once, card reaches
  `Review`, and the evidence field contains a real `run_id`; tampered digest → `failed`.
- **Risk:** trust feedback changes (the old path emitted `Blocked`). Rollback: feature flag
  `orchestrator.ticket_verifier = "legacy"` restored.
- **Remove** the in-repo test that asserts executor count 0 / card `Blocked`.

### AUTO-02 — one claim error kills the server
- **Files:** `crates/plugins/delegation/phoenix-orchestrator/src/lib.rs:807-815`; `serve.rs:1012-1021`.
- **Design:** pass a **child** `CancellationToken` to each worker (`shutdown.child_token()` or
  one token per worker group). On `claim_next_task` error: log with error class, emit an audit
  event, back off via the existing bounded backoff, and `continue`. Only fatal process errors
  (e.g. storage permanently unavailable after N retries) may cancel the global token.
- **Test:** inject one transient `claim_next_task` failure; assert global token not cancelled,
  HTTP `/api/health` still 200, and the next tick successfully claims.
- **Risk:** low; bounded retry must not become a hot loop — assert minimum backoff interval.

### AUTO-03 — kill switch never released
- **Files:** `phoenix-supervisor/src/supervisor.rs:396-404,450-458`; `phoenix-goal-engine/src/goal_engine/mod.rs:168-176`; `phoenix-agent/src/scoped.rs:108-112`.
- **Design:** when engaging the switch, write `(engaged_at, reason, release_after)` into the
  persisted journal/estop record with a configured TTL (`service.kill_switch_ttl_secs`, default
  derived from backoff ceiling). On each supervisor heartbeat after cooldown, if the server is
  healthy: call the existing `set_kill_switch(false)` path (add it if absent), write an audit
  event, and emit a health signal so autopilot stops silent-skipping. Goal engine must expose
  `autopilot_suppressed` in health rather than only in `last_tick_note`.
- **Test:** simulate crash loop → switch `true` + one escalation; advance clock + healthy probe →
  switch `false`, exactly one escalation, autopilot `last_tick_at` advances.
- **Risk:** premature release during a genuine ongoing incident — enforce cooldown + N healthy
  heartbeats and let an operator-pinned switch (explicit estop) remain latched.

**Gate G1:** all three P0s fixed with tests; 60-minute live QA run with two injected transient DB
errors — server stays up, cards reach `Review`, autopilot ticks continue.

---

## 4. Wave 2 — Data honesty and durability (5–7 days)

### 4.1 Honest SSE and cost (AL-03/04/05/06, AL-02, DL-02)
| ID | Fix |
|---|---|
| AL-03 | `runs_surface.rs:159-189`: replace `Err(_)` with typed error handling; on any DB error emit `event: error` with `{"message":...,"last_seq":...}` then close. Cursor-status failure must not set `last_sent` to "caught up". |
| AL-04 | `integrations/browser.rs:245-299`: add `stream_deadline_secs` from config; on expiry emit error event with last seq and close. Propagate journal error detail through central mapper. |
| AL-05 | `phoenix-agent/lib.rs:7295`: change usage to `Option<Usage>`; sink records `usage_reported=false` when absent; UI shows "unknown", never 0 tokens. |
| AL-06 | `host-composition/usage.rs:42-44,49-73`: store `cost_micros: null` + `cost_is_estimated`; `record()` returns a Result surfaced into run diagnostics. |
| AL-02 | `engines.rs:222-246`: map `PhoenixError::Unavailable → 501`; counts nullable when health row absent. |
| DL-02 | Central mapper for all 142 `unavailable()` fallbacks: `Unavailable → 501 {"unimplemented":true,...}`. Never `Ok(vec![])`. Implement typed repos for the two live surfaces first (harness, extraction health). |

### 4.2 Durable storage (S-01…S-11, S-13)
| ID | Fix |
|---|---|
| S-01 | Add `TTL` or scheduled owner-scoped pruning to `message`, `agent_message`, `audit_event`, `usage_record`, `run_event`, `task_event`, `workforce_event`, `ops_notification`; retention days from config (default 90 for events, 365 for messages). Index `(owner_id, created_at)`. |
| S-02 | Implement `SurrealStore::checkpoint()` using the engine's real WAL checkpoint (not SQLite `PRAGMA`); recovery calls it; if unsupported, remove the action and stop reporting it. |
| S-03 | Move checkpoint/journal/idempotency stores to SurrealDB keyed by `(owner_id, run_id/key)`; load on startup; keep in-memory cache as a projection only. |
| S-04 | `connection/mod.rs:911-932`: timeout → `Err(PhoenixError::Storage(...))`, never `Ok(())`. |
| S-05 | Keep the reserved listener open until the sidecar confirms bind, then verify engine `/health` (not just TCP connect) before setting `settings.endpoint`. |
| S-06 | Allocate `source_sequence` from a durable DB counter in the same transaction as the audit row; propagate append errors. |
| S-07/08/09 | Add `owner_id` to audit trait+queries+index; scope group-message reads by owner and group membership; give proactive sweeps a per-owner cursor. |
| S-10 | Store configured `owner.json` value in the repair marker; on mismatch, re-run repair or refuse startup with an actionable error. |
| S-11 | `verify_backup()` must validate manifest namespace/database/owner against target; refuse restore into the active target; perform an atomic switch (or require explicit restart with the restored path). |
| S-13 | Add bounded retry with jitter on retryable write/transaction conflicts in `transaction()`; propagate audit/usage failures. |

### 4.3 Service log/WAL (SL-01, SL-02, SL-03, SL-13)
- Make `RotatingLog::rotate()` size-gated; use `rotate_if_needed()` in recovery (SL-01).
- Route `TeeWriter` through the rotating writer for `supervisor.log` too (SL-02).
- Disk check must trigger a protective action (kill switch / stop writes / prune oldest logs), not just warn (SL-13).

**Gate G2:** all above tests green; 24-hour soak with synthetic high-volume writes shows bounded
table counts, WAL and logs; injected SSE/DB failures produce explicit error events; usage shows
"unknown" for streams without usage.

---

## 5. Wave 3 — Single-source configuration (3–5 days)

| Task | Fix |
|---|---|
| HC-01 | `setup.sh`: derive base URL from `config/endpoints.json` via the same helper pattern as `scripts/e2e-smoke.sh`; support `PHOENIX_HOST`/`PHOENIX_PORT`/`PHOENIX_URL`. |
| HC-02 | Remove `DATABASE_VERSION` from `surreal_sidecar.rs`; load `versions.json` through shared config; derive discovered path from that version. |
| HC-03 | Add `config::owner::local_owner_scope()` used by `serve.rs`, `companies.rs`, `peer_network.rs` **and** migration substitution (HC-10). |
| HC-04 | Remove literal model fallbacks; return empty list + explicit "no models configured" and read default from config. |
| HC-05/06 | Inject configured Surreal endpoint into durable plugin and `SurrealEndpoint::default` (or remove the `Default` impl and fail closed). |
| HC-07/09 | Voicebox and tray script hosts from `ports::host()` / `PHOENIX_VOICEBOX_URL`; no silent fallback. |
| HC-08/14 | `qa-crud-smoke.ps1` and `onboard.rs` use config/env values. |
| HC-11/12 | Repo slug and tool versions from a single repo-metadata config / `versions.json`; CI asserts package.json matches. |
| HC-13 | One default-model resolver used by doctor, agent and UI; `phoenix.toml` and `llm.yaml` cannot disagree silently. |
| HC-15…17 | Move model-id heuristics to catalog metadata; parameterize probe port; replace token-shaped placeholder. |
| HC-18 | Rewrite drift checker with the full pattern set, narrow allowlists to generated fixtures only, and make CI **blocking**. |

**Gate G3:** drift gate fails on each planted literal class; zero findings from HC-01…HC-14; config-consistency doctor green.

---

## 6. Wave 4 — Plugin composition and weight (4–6 days)

| ID | Fix |
|---|---|
| PA-01 | Make `WorkspacePlugin` board operations delegate to `KanbanService`/`SurrealKanbanStore`; delete `WorkspaceState.boards` card mutation. API parity test: create via `/api/workspace`, read via `/api/kanban`, restart → persistence. |
| PA-02 | Wire a file-backed `PluginStateStore` at host startup (JSON under `registry_root()`); restart test proves activations/grants survive. |
| PA-03 | Consolidate external mounts onto verified catalog path; remove dead unverified mount or make it fail closed; call `deactivate()` in `Drop` fallback. |
| PA-04/05/06/08 | Remove no-op plugin impls and dead wrappers/orphan crate; keep tool libraries. |
| PA-07 | Build one `ToolRegistry`, share via `Arc`; family bundles filter names without reconstructing. Assert one `with_policy()` call. |
| PA-09 | Single construction path for `MemoryService`, `Scheduler`, audit recorder via `plugin_host.service::<T>()`. |
| PA-10/11 | Default `code-mode`/`computer`/`multimodal` off; move `kv-mem` under `embedded-db` only. Assert `cargo tree` excludes `boa_engine`/`kv-mem` in the lean build. |
| PA-13 | Declarative manifest-driven mounting; synthetic plugin must be mounted or loudly rejected. |
| PA-14 | Replace byte-hash duplicate reports with an architectural reachability report. |

**Gate G4:** exactly one card store, one filesystem plugin, one registry construction, persistent plugin state, lean dependency tree verified with `cargo tree`.

---

## 7. Wave 5 — Frontend long-session readiness (4–6 days)

| ID | Fix |
|---|---|
| FE-01 | Fail startup when no `index.html` exists, or serve diagnostic HTML; add frontend dir to doctor; remove 307-to-dev-server fallback. |
| FE-02 | `BrowserSessionGate`: revalidate `/api/v1/auth/me` on visibility change and any 401; on confirmed 401 → sign-in with "session expired"; split 401 vs 403 in `errMsg`. |
| FE-03 | Tri-state preference/soul reads; on failure keep current UI and show reason; never silently reset to defaults. |
| FE-04 | Await preference/name writes; success only after server confirmation; rollback optimistic toggles on failure. |
| FE-05/06 | Implement IndexedDB archive with per-thread/global cap + TTL + LRU eviction; expose stats and clear control; align E2E; add to release gate. |
| FE-07 | `Promise.allSettled` bootstrap with per-surface error banners. |
| FE-08 | Reuse `fetchCommands()`; show "registry unavailable" instead of empty palette. |
| FE-09/10 | SSE clients expose `connecting/online/offline`, bounded backoff, refetch on reopen, and a disclosure frame on malformed runtime data. |
| FE-11…14 | Owned/cancelled notice timers; explicit cache policy for non-hashed assets; document unauthenticated shell; remove dead state. |

**Gate G5:** 8-hour browser soak: memory bounded, session expiry handled, failed writes visible, no 307 fallback; E2E green and in the release gate.

---

## 8. Wave 6 — Always-on lifecycle (3–5 days, product decision required)

| ID | Fix |
|---|---|
| SL-01/02 | Size-gated rotation; verify `server.log` remains present and current during a live soak. |
| SL-03 | Real checkpoint path (from Wave 2); WAL bounded. |
| SL-04/05 | Single persisted cooldown owner; kill switch releases per AUTO-03; watchdog stands down for the full configured window. |
| SL-06/15 | PID identity predicate unified (`Phoenix|Unknown` alive; `Other` stale); `stop.request` carries PID/timestamp and expires. |
| SL-07 | **Product decision:** implement a real Windows Service / `/SC ONSTART /RU SYSTEM` path for true unattended reboot survival, or formally document auto-logon as a prerequisite and gate the "always-on" claim. |
| SL-08/10/11 | Canonical install path + atomic versioned swap; persist scope; honor/document `service.enabled`. |
| SL-12/13/16 | Supervisor-managed DB lock/orphan reaping; protective action on low disk; streaming bounded `service logs`. |
| SL-14 | Prune stale launchers after successful activation. |

**Gate G6:** simulated reboot-without-login leaves the agent running (or the documented prerequisite is enforced); no log loss; no stale PID lies; 3 simulated restarts with bounded backoff.

---

## 9. Wave 7 — Autonomy completeness (5–7 days)

| ID | Fix |
|---|---|
| AUTO-04 | Add `pub mod selfheal;` and invoke `inspect(default_detectors(), ...)` in the turn loop with bounded retry injection. |
| AUTO-05 | Wrap goal autopilot in `spawn_supervised`; add `last_tick_at` staleness health check. |
| AUTO-06 | Probe only the provider actually used by each automation job; prolonged `Skipped` becomes terminal/auto-disabled with explicit reason. |
| AUTO-07 | Seed low-risk `Act` trust or expose an explicit unattended bootstrap mode; document bootstrap. |
| AUTO-08/09 | Persist real `failed`/`blocked` outcomes; `Ready` only with real evidence; remove fabricated summaries. |
| AUTO-10 | Set `evolution.eval_model` to a configured id; validate all model ids at config load and run start. |
| AUTO-11 | Ship bounded default completion checks or an explicit attested-completion policy; document Windows sandbox requirement. |
| AUTO-12…16 | Gate proactive loop on `enabled`; prune expired signatures; dead-letter effects + ≥30 s fallback; bounded auto-review for low-risk tasks; wire evolution scheduler and enforce concurrency. |
| AUTO-17…19 | Uniform `MissedTickBehavior::Skip`; apply catch-up grace; clean repair/idle maps. |

**Gate G7:** fresh install reaches an `Act` card with no human bootstrap; injected provider failure does not skip jobs forever; selfheal breaks a repeated-tool loop before the step cap; no fabricated completion in any ledger.

---

## 10. Wave 8 — P2/P3 sweep (2–3 days)

Work the remaining P2/P3 items in the audit tables in file order, batching by crate so each crate
gets one final check + test run. Rule: no batch may reopen a previous gate. Notable items:
SL-02/14/16, HC-15…17, PA-04/12/14, AL-02/06/07/08/DL-01, S-12/14/15/16/18/19,
FE-06…FE-10/FE-12, AUTO-12…AUTO-19.

**Gate G8:** audit document updated — every finding has a status (`fixed+tested`, `intentional+documented`, or `deferred` with owner and date); zero open P0/P1.

---

## 11. G-H — Build, install and re-verify (blocking)

1. On a ≥16 GB machine: `cargo build -p phoenix-cli -j 1` (release via `.\start.ps1` for the final binary).
2. Back up `%APPDATA%\phoenix\bin\phoenix.exe`; install the new binary; restart service + tray.
3. Re-run the full verification battery against the **new** binary:
   - `phoenix doctor` → 0 failed; `capabilities --json` → 0 FAIL rows (QA-138 fixed or accepted)
   - 2-round API sweep (644 GETs) → zero 500s; 501s only where intentional
   - CLI matrix (3 rounds), browser 6-view sweep, chaos probes, bot lifecycle, SSE turn, permalink
   - `cargo check` exit 0; `pnpm test` 3129/3129; E2E green
4. Record binary hash, timestamp and all outputs in the audit evidence log.

**Gate G-H:** installed binary hash == built binary hash; all live checks green.

---

## 12. Soak protocol (30–90 days, compressed where noted)

| Window | Injections | Metrics / success criteria |
|---|---|---|
| Day 0–3 | none | baseline row counts, WAL size, RSS, p99 API latency, log disk |
| Day 3 | 1 transient DB claim error, 1 provider timeout | server stays up; no global cancellation; explicit error events |
| Day 7 | forced supervisor restart (kill server) | bounded backoff; kill switch releases; autopilot resumes; no orphan DB |
| Day 14 | 100 k synthetic events + 500 threads × messages | retention bounds counts; p99 within 2× baseline; dashboard bounded RSS |
| Day 21 | reboot / logoff without login | agent returns automatically (or documented prerequisite enforced) |
| Day 30 | backup + restore drill into a QA namespace | manifest validated; restored row counts match; active store switch verified |
| Day 45 | corrupt one model output stream | selfheal intervenes before step cap; usage reported as unknown |
| Day 60 | expire session in a browser tab | UI shows "session expired", no silent permission errors |
| Day 90 | final snapshot | zero unexplained 500s, zero unbounded growth, no P0/P1 regressions |

Artifacts: daily `config/qa/soak/<date>.json` with metrics; final report appended to
`PRODUCTION_READINESS_AUDIT.md`.

---

## 13. Commit strategy and rollback

- One commit per wave (or per P0), each green on its own gate; message format
  `fix(<domain>): <summary> (QA-xxx/AUTO-xxx)`.
- Each commit must leave `cargo check`, `pnpm test`, drift check green.
- Rollback = revert that single commit; no fix may depend on an unreleased later wave.
- Feature flags for high-risk switches: `orchestrator.ticket_verifier`, `service.kill_switch_ttl_secs`,
  `proactive.unattended_bootstrap`, `ui.indexeddb_archive` — default to the safe new behavior only
  after the wave gate passes.

---

## 14. Final sign-off checklist

- [ ] G0 baseline archived; drift gate blocking
- [ ] G1 three P0s fixed + 60-min failure-injection run
- [ ] G2 honesty/durability green + 24 h high-volume soak
- [ ] G3 zero hardcoding findings; config-consistency doctor green
- [ ] G4 one card store, one filesystem plugin, one registry, persistent plugin state, lean tree
- [ ] G5 8-hour browser soak green; E2E in release gate
- [ ] G6 reboot/logoff behavior accepted; no log loss; no stale PID lies
- [ ] G7 unattended autonomy reaches terminal states without human bootstrap
- [ ] G8 zero open P0/P1; all findings dispositioned
- [ ] G-H new binary installed from reviewed source
- [ ] Day-30/60/90 soak evidence attached
- [ ] Product decision recorded: per-user logon app vs session-0 always-on service

**Only when every box is checked** may Phoenix be described as a full production-ready,
always-on proactive AI agent. Until then: "core agent operational; production readiness in progress".

---

## 15. Gate-hardening addendum (2026-11-28)

This addendum exists because the waves above were being marked green by gates that could not fail.
It is a prerequisite for W0/G0, not a new wave.

| Gate | Defect found | Disposition |
|---|---|---|
| PA-14 plugin reachability | Consumer corpus included `config/qa/plugin-reachability.json`, the checker's own output; every plugin id matched itself. Workspace-wide seam booleans granted free consumers; 12 unresolved registrations were non-failing. Result: 85/85 reachable, 0 unreachable. | **Fixed in `scripts/qa-plugin-reachability.ps1`** (self-report excluded, seams informational, unresolved fail). New baseline: 7 reachable, 78 unreachable, 12 unresolved → the gate fails and the plugin-composition wave (W4) has real work. |
| QA-117 parity drift | CI step uses `-ReportOnly`; old script exited 0 unconditionally in that mode and only checked file existence in split-crate mode. | **Fixed in `scripts/check-parity-drift.ps1`**: `-ReportOnly` is display-only, stub/empty modules and zero re-exports fail. Parent must still rename the CI step (audit §8 snippet). |
| CRUD smoke | `status=0` (connection refused / server down) was not a bug; empty 200 bodies were not flagged; empty manifest → zero requests, green run. | **Fixed in `scripts/qa-crud-smoke.ps1`**. |
| HC-18 endpoint drift | Files >2 MB were skipped; allowlists are file-wide and contain `cross-scope: … patch pending` entries. | **Partial**: large-file skip removed; exact-literal allowlists still required (see audit §8 snippet). |
| Arch gates G2–G12 | `tests/{crates,integration}/phoenix-arch-tests/gates.rs` are never compiled: no `phoenix-arch-tests` crate exists. `g12` also rebuilt its baseline from current findings. | **Blocked** outside this scope: restore the crate + baseline files, then the corrected exact-baseline assertion will run. Until then no "gates green" claim is valid. |

**Negative controls:** `tests/qa-gates/gate_self_test.ps1` exercises the parity gate with an empty
route module and the CRUD smoke against a closed loopback port, asserting non-zero exits (4/4
local cases pass). WIRE THIS INTO CI in the workflow file (out of scope here).

**Updated G0 requirement:** before Wave 1 starts, plant a literal in a source-of-truth-adjacent
file **and** in an allowlisted file; both must fail the drift gate. Run the self-test above.
Re-run plugin reachability; it must fail on the 78 unreachable definitions (W4 owns clearing them).

---

## 16. Current disposition — duplication consolidation reconciliation (2026-11-28)

> Historical plan, not a live checklist. This section records which consolidation waves landed
> after this document was written. It upgrades **no** G0–G8/G-H gate here: `docs/STATUS.md` is the
> single current-status source, and `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §4/§7 is the live
> duplication plan. Wave numbers differ by design (see banner).

**Plan of record:** `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` (added by `0776992`; §4 roadmap
W0–W6, §7 progress tracker — the §7 boxes are stale relative to the commits below).

| Consolidation wave | Status | Commit evidence |
|---|---|---|
| W0 governance / status layer | **FIXED** | `e8b0a5f`, `133dd5e`, `0776992`, `25167d9` |
| W1 additive shims + characterization | **FIXED** | `fe997ca`, `99f8a15`, `356855a`, `dc86780`, `fcd9cb0`, `6cea256` |
| W2 low-risk cutovers | **FIXED** | `8884078`, `b211075`, `079fec7`, `0776992` |
| W3 scheduler + work execution | **FIXED** | `f09033f`, `f21139a`, `cc4ab2b` |
| W4 storage | **PARTIAL** | `0fabb34`, `35d15f3`, `8ce0c53`, `898fd29`, `83719f1`, `82ee8dd`, `a6d7465`, `bd112f3` |

**Corrections to stale claims in §15 / §14 (evidence only, no new gate verdict):**
- §15 arch gates "**Blocked** outside this scope" → **FIXED**: `25167d9` added
  `crates/kernel/phoenix-arch-tests/` with baselines and `src/` and wired it as a workspace member
  (`Cargo.toml:95-97`); `tests/{crates,integration}/phoenix-arch-tests/gates.rs` are real targets.
- §15 HC-18 "exact-literal allowlists still required" → **FIXED for the allowlist half** by the
  same `25167d9` ("exact (file, literal) drift allowlists; no gate weakened").
- §15's "78 unreachable definitions" is superseded: `config/qa/plugin-reachability.json` after
  `25167d9` reports 85 definitions / 18 registered / 13 reachable / **12 unreachable** /
  57 library-only / 3 family-template / 12 unresolved registrations. 12 unreachable + 12
  unresolved remain open, not cleared.
- §14 boxes stay unchecked: G-H, soak and the installed-binary re-verification have no evidence.

**Genuinely open (do not mark done):**
- **OPEN — W4 cutover; staged migrations opt-in, not enabled by default.** `0026`–`0029` are staged
  and require `PHOENIX_STORAGE_CONSOLIDATION=1`
  (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs:118-133`; gated in
  `.../phoenix-surreal-engine/src/connection/mod.rs:450,542`); `PHOENIX_CONSOLIDATION_WRITE_LEGACY`,
  `_READ_LEGACY`, `_ALLOW_UNSCOPED` default off (`migrations.rs:105-116`); no `0030` destructive drop.
- **OPEN — mirror deletions plan-only.** `config/qa/delete-gate-check-all.json:5-6` = 0 candidates /
  0 failed; `config/qa/mirror-triage.json` and the hardened `scripts/qa-mirror-manifest.ps1`
  (`a6d7465`) are planning evidence only. No S5 deletion executed.
- **OPEN — binary rebuild + live smoke (§11 / G-H):** no completed build, install, restart, binary
  hash or re-run live battery evidence.
- **OPEN — §12 30–90 day soak:** no `config/qa/soak/<date>.json` artifacts.
- **PARTIAL — `docs/STATUS.md`:** `partial-fallback` regeneration of `config/qa/status.json`
  (no cargo metadata); four BOM-prefixed reports carry `parse_error` and render as `{}`.
