# Phoenix AI Agent — Full-Codebase Production Readiness Audit

**Type:** automated multi-agent audit (7 parallel read-only auditors + parent verification)
**Branch / commit:** `main` @ `6981da3`
**Date:** 2026-11-27
**Question:** is Phoenix a full production-ready, always-on, proactive AI agent — plugin-based,
duplication-free, lightweight, configuration-driven, and able to run for months without human
involvement?

> **Re-audit note (2026-11-28):** §3–§6 are the original findings and their `file:line` values
> refer to commit `6981da3` (several are now stale). **§7 records the implementation pass;
> §8 records the adversarial QA-gate re-check with current code evidence.** Where §7 and §8
> disagree, §8 wins: several "FIXED" claims were made on the strength of gates that could not
> fail. No full build/install evidence was found; G-H remains FAIL.
>
> **HISTORICAL SNAPSHOT — NOT THE CURRENT STATUS SOURCE.** §5–§8 are point-in-time audit results,
> not a live dashboard. The single current-status source is **`docs/STATUS.md`** (generated from
> `config/qa/status.json`); the live consolidation plan is **`DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`**.
> **§9** reconciles this document with the consolidation commits: W0–W3 landed, W4 is partial,
> G-H and the 30–90 day soak remain open. Where §5–§8 conflict with §9, §9 wins.

---

## 1. Executive summary

**114 findings across 7 domains: 3×P0, 40×P1, 52×P2, 19×P3.**

**Overall verdict: Phoenix is NOT a full production-ready, always-on, proactive AI agent today.**
It is a capable supervised agent with a solid core (bounded agent loop, fail-closed approvals,
good plugin kernel, checksummed migrations, honest error plumbing in most UI sections). The
gaps are concentrated in three places that directly contradict the stated goal:

1. **Autonomy is broken at the last mile (3×P0):** the proactive ticket worker never executes a
   turn; one transient task-claim error cancels the whole server; a crash-loop kill switch is
   never released, silently freezing autopilot (AUTO-01/02/03).
2. **Nothing is durable/bounded for months unattended:** append-only tables have no retention,
   recovery/checkpoint/idempotency state is RAM-only, health checks pass on DB timeout, and the
   WAL checkpoint action is an `unavailable()` stub (S-01…S-11; SL-01/03).
3. **"No hardcoded anything" is not true, and the gate can't detect it:** install-specific
   literals remain in setup/sidecar/owner/model paths, and the drift checker is non-blocking in
   CI with allowlists covering nearly all offenders (HC-01…HC-14; HC-18).

**Single most important blocker:** AUTO-01 + AUTO-02 + AUTO-03 — without fixing these, the agent
cannot make unattended progress and can be stopped by a single transient DB error.

**Live status:** the installed binary is older than the reviewed source. Service, tray, database,
browser UI and a supervised agent turn are healthy, but the reviewed fixes are not live until a
full build/install on a ≥16 GB machine is completed (gate G-H).

---

## 2. Methodology

- Seven independent agents audited disjoint slices of the full codebase, read-only:
  1. Always-on service lifecycle / watchdog / crash recovery / long-run stability
  2. Proactive & autonomous subsystems (goals, cron, superagent, evolution)
  3. Plugin architecture, duplication, dead features, binary weight
  4. Hard-coded values, secrets, machine paths, config drift
  5. Agent-loop reliability, error masking, fake-data surfaces
  6. Storage/database durability, migrations, growth, isolation
  7. Frontend production UX / unattended operation
- Parent agent verified the live chain (frontend ↔ backend ↔ database), ran repeated API/CLI/
  browser/chaos test batteries, and cross-checked each report against source.
- Severity: **P0** blocks correctness/security; **P1** blocks production use; **P2** degrades
  quality; **P3** cosmetic/minor. Every finding carries file:line, root cause, minimal fix and a
  regression-test idea where practical.
- No auditor modified code or ran builds; all findings are proposals until verified and applied.

---

## 3. Findings by domain

### 3.1 Always-on service lifecycle — 16 findings (2×P1, 12×P2, 2×P3)

**Verdict: NOT production-ready for months unattended.** Solid core design (atomic journal/PID
writes, instance lock, heartbeat, bounded restart history, orphan-server reclamation, operator
escalation), but log rotation, reboot activation and the WAL checkpoint stub break the
"set it and forget it" premise.

| ID | Sev | file:line | Defect (evidence) | Minimal fix |
|---|---|---|---|---|
| SL-01 | **P1** | `recovery.rs:233-246`, `logs.rs:66-86`, `supervisor.rs:249` | `[L]` Logs rotated every 5 min with no size gate; the live `server.log` is renamed while the server holds it open, so only `.1..10` exist and current output is unreachable. | Size-gate rotation; never rotate the active writer's file. |
| SL-07 | **P1** | `service.rs:992-1014` | `[L]` Task XML is `/SC ONLOGON /RL LIMITED`; nothing survives logoff/reboot without an interactive login. | Add a real Windows Service / `/SC ONSTART /RU SYSTEM` path, or document auto-logon as a hard prerequisite. |
| SL-03 | P2 | `recovery.rs:289-318` (was 211-231) | `[L]` Every 5 min the WAL checkpoint action fails: `execute_statement` is an unimplemented facade path; 50 MB WAL is never truncated. | Implement typed `checkpoint()` or remove the claim. |
| SL-04 | P2 | `supervisor.rs:396-404,450-458` | `[S]` Crash-loop engage latches kill switch and escalates, but no release path exists; repeats indefinitely. | Release after cooldown + healthy probe. |
| SL-05 | P2 | `service.rs:869-871`, `supervisor.rs:539-551` | `[S]` Watchdog cooldown (600–3600 s) neutralized: supervisor clears `journal.crash_loop` after ≤60 s. | Single persisted cooldown owner. |
| SL-06 | P2 | `state.rs:249-270`, `service.rs:617-620` | `[S]` PID reuse (`ProcessIdentity::Other`) reported as Running; `stop` waits 45 s and lies. | Treat Other as stale; unify identity predicate across stop/status/ensure. |
| SL-08 | P2 | `service.rs:253-286,407-413` | `[S]` Fallback install deletes all `phoenix*` in `bin`; tasks can point at a deleted binary. | Versioned atomic swap; one canonical `program_path()`. |
| SL-09 | P2 | `supervisor.rs:175,483-503` | `[S]` `attempt` never resets after health; backoff permanently maxes out. | Reset after healthy streak. |
| SL-10 | P2 | `service.rs:592,624` | `[S]` `scope=false` hard-coded in start/stop/status; system install mismanaged on Linux. | Persist and reload scope. |
| SL-11 | P2 | `service.rs:189-190`, `phoenix.toml:921` | `[S]` `service.enabled=false` ignored by lifecycle; misleading config knob. | Honor or rename/document. |
| SL-12 | P2 | `surreal_sidecar.rs:15-35` | `[S]` Forced kill skips `Drop` → orphan `surreal-db` locks data dir (dormant here: remote endpoint configured). | Supervisor-managed DB lock/reaping. |
| SL-13 | P2 | `recovery.rs:248-274` | `[L]` Disk check only warns; ~66 MB/hour observed loss, no protective action. | Escalate/prune on low disk; bound WAL. |
| SL-15 | P2 | `state.rs:193-211`, `service.rs:714-717` | `[S]` `stop.request` has no expiry/PID; crashed stop → permanent stand-down. | Add PID/timestamp + expiry. |
| SL-02 | P2 | `service.rs:1088-1106`, `logs.rs:5-17` | `[L]` `supervisor.log` 6.3 MB, never rotated; `service logs` reads it all. | Rotating writer + bounded tail. |
| SL-14 | P3 | `service.rs:347-353` | `[L]` Two agent launchers; Task XML points at older one (harmless today). | Prune after successful activation. |
| SL-16 | P3 | `service.rs:684-702` | `[S]` `service logs` `read_to_string` on every file — unbounded memory. | Streaming bounded tail. |

**Required before sign-off (per auditor):** SL-01, SL-03, SL-04, SL-05, SL-06, SL-07, SL-13,
plus a soak test spanning multiple simulated restarts and a reboot-without-login.

### 3.2 Proactive / autonomous subsystems — 19 findings (3×P0, 8×P1, 5×P2, 3×P3)

**Verdict: NOT an always-on proactive agent.** Most loops are constructed and several have good
bounds/terminal states, but the chain from "loop running" to "work completed without a human" is
broken in multiple independent places. Trust/guardian/approval gates are defensible safety design,
but as configured they need human decisions to bootstrap or settle work.

| ID | Sev | file:line | Defect | Fix |
|---|---|---|---|---|
| AUTO-01 | **P0** | `serve.rs:2032-2075` (was 2068-2070), `ticket_worker/.../report_verification.rs:69-129` (was 40-50) | Ticket worker claims cards but never runs an agent turn; `RequiredTicketReportVerifier::preflight()` always returns `Err`, so executor is never called. Cards go straight to `Blocked`. | Real durable-receipt verifier, or omit placeholder and mark unverified |
| AUTO-02 | **P0** | `orchestrator/lib.rs:807-815` | One transient `claim_next_task` DB error calls global `shutdown.cancel()` — all workers AND the HTTP server stop; supervised restart cannot fire. | Child cancellation token; back off and continue |
| AUTO-03 | **P0** | `supervisor.rs:396-404,450-458`, `goal_engine/mod.rs:168-176` | Crash loop engages fleet kill switch, never released; autopilot silently skips every tick indefinitely. | TTL/health-based auto-release with audit event |
| AUTO-04 | **P1** | `phoenix-agent/lib.rs:32-54` vs `selfheal/` | Self-heal detectors (repetition, phantom tool, gaslighting, XML recovery) are **not declared as a module** — never run; unattended turns can spin to step cap. | `pub mod selfheal;` + invoke in turn loop |
| AUTO-05 | **P1** | `goal_engine/mod.rs:208-225` | Goal autopilot uses bare `tokio::spawn`; a single panic kills it permanently; no staleness health check. | Supervised restart + `last_tick_at` check |
| AUTO-06 | **P1** | `automations/service.rs:608-635,445-463,524-545` | With Ollama enabled but down, all agent automations `Skipped` forever; `Skipped` does not increment error count → auto-disable never fires. | Probe only the job's model provider; terminal skip |
| AUTO-07 | **P1** | `proactive/engine.rs:799-814`, `trust.rs:9-15,34-40` | Fresh install emits only `Ask` cards; `Act` needs L4 trust and ≥8 human decisions, but the only non-human accept path (ticket worker) is broken (AUTO-01). | Seed trust for low-risk kinds or explicit bootstrap mode |
| AUTO-08 | **P1** | `serve.rs:2173-2196` | Capability-ledger items written `completed` with fabricated summaries even when agent produced nothing. | Persist actual state; require real evidence |
| AUTO-09 | **P1** | `serve.rs:2020-2028` | `ServerAutonomousTicketExecutor` returns `Ready` on timeout/model failure/fallback with fabricated summary (masked by AUTO-01). | Failure paths return `Failed`/`Blocked` |
| AUTO-10 | **P1** | `phoenix.toml:982`, `evolution/config.rs:132-175` | Evolution fails on first model call: `eval_model = "default-chat"` is not configured; validation never checks model ids. | Set a configured id + validate at load |
| AUTO-11 | **P1** | `superagent_runtime.rs:704-707`, `superagent/config.rs:192,204,294` | Every superagent assignment ends `Blocked` (no default completion checks); Windows shell denied by default. | Bounded default checks or explicit attested policy |
| AUTO-12 | P2 | `proactive/plugin.rs:169-172,230-250` | `enabled=false` never read; tick loop continues once activated. | Gate loop on config |
| AUTO-13 | P2 | `proactive/inbox.rs:127-133,141-149` | `prune_expired()` never called; expired signatures permanently dedupe future signals. | Prune at tick start |
| AUTO-14 | P2 | `superagent/effects.rs:247-283`, `coordinator.rs` | Permanently failing effects retry every ~60 s forever, no dead-letter; fallback polls every 2 s. | Max attempts → `dead`; raise fallback interval |
| AUTO-15 | P2 | `orchestrator/lib.rs:951-974`, `api/lib.rs:4764-4796` | Failed-acceptance tasks sit in `verifying` until an operator API call. | Bounded auto-review for low-risk tasks |
| AUTO-16 | P2 | `evolution/scheduler.rs:45-154`, `router.rs:8-29` | `max_concurrent_jobs` not enforced; evolution routes stubbed with hard-coded zeros; scheduler never wired. | Wire scheduler, enforce limit |
| AUTO-17 | P3 | `serve.rs:1646-1647,1756-1757,2071-2072,2407-2408` | Several workers use `MissedTickBehavior::Burst` → immediate catch-up storms. | Set `Skip` uniformly |
| AUTO-18 | P3 | `scheduler/lib.rs:173-195`, `phoenix.toml:404-405` | `catch_up_grace_seconds=120` ignored; months-overdue job claims immediately. | Apply grace filter |
| AUTO-19 | P3 | `goal_engine/mod.rs:68,703-789`, `supervise.rs:141-153` | Repair rounds recreate tasks for still-failed items; `idle_ticks` entries never cleaned. | Track handled ids; clean terminal entries |

**Bright spots (verified present):** cron re-arm fix (QA-122); proactive inbox bounded attempts +
exponential backoff to `dead`; signature set capped at 20,000; most workers supervised with capped
backoff; automations auto-disable after 10 errors; one-shot jobs reach `Completed`; goal stages have
real terminal states.

**Required before sign-off:** AUTO-01, AUTO-02, AUTO-03, AUTO-04, AUTO-05, AUTO-06, AUTO-07,
AUTO-08, AUTO-09, AUTO-10, AUTO-11, then a multi-week soak with injected DB/provider failures.

### 3.3 Plugin architecture / duplication / weight — 14 findings (2×High/P1, 9×Medium/P2, 3×Low/P3)

**Verdict:** the plugin *kernel* is disciplined (real lifecycle: dependency ordering, grant checks,
panic isolation, rollback, effects/seams/listener release, bounded health checks, explicit
`shutdown()` on exit). The problem is the **composition layer**: three overlapping plugin manifest
models, an unwired persistent state store, unreachable pinned catalog, no-op plugin shims, two
card stores, two filesystem plugins, double-built services, default-on heavy features, and ~12
full `ToolRegistry` reconstructions at startup. Duplication reports measure byte-identical
functions, not single-source-of-truth.

| ID | Sev | file:line | Defect | Fix |
|---|---|---|---|---|
| PA-01 | **High** | `company-workspace/src/lib.rs:302,1429-1499` vs `phoenix-kanban/.../card.rs:164` | Two live card stores for the same `KanbanCard`; workspace board is in-memory, kanban is persistent. Both registered by default. | Consolidate workspace board onto `KanbanService` |
| PA-02 | **High** | `phoenix-plugins/registry.rs:283-317`, `host-composition/lib.rs:396-431` | Persistent `PluginStateStore` trait exists but is never wired; enable/disable + grants reset every restart. | Wire a file-backed store at startup |
| PA-03 | Medium | `phoenix-plugins/host.rs:743-773,938-944` | SHA-256 catalog pin verification unreachable (`load_catalog` never called); unverified external mount path; `Drop` never deactivates. | Consolidate onto verified mount; deactivate in `Drop` |
| PA-04 | Low | `capability_registry.rs:26-91` | `CapabilityRegistry` exported but used only by its own tests; real lookup is string+TypeId. | Remove module/re-exports |
| PA-05 | Medium | `phoenix-filesystem`, `phoenix-bash`, `phoenix-computer`, `phoenix-documents` plugin.rs | Four plugins whose `activate()` only logs — no tools/services/routes registered, never constructed by hosts. | Remove shim impls, keep tool libraries |
| PA-06 | Medium | `phoenix-filesystem/src/lib.rs:34` vs `phoenix-tools/lib.rs:6857` | Two `FilesystemPlugin` types with overlapping capabilities; only one mounted. | Consolidate; shim becomes pure library |
| PA-07 | Medium | `phoenix-tools/builtins.rs:46-51,82-92`, `host-composition:1171-1186` | 11 tool-family bundles each build a full `ToolRegistry` then keep 2–11 names — ~12 full reconstructions at startup. | Build one registry, share via `Arc` |
| PA-08 | Medium | `scheduler-cron/src/cron/plugin.rs:15`, `phoenix-workflow/` | `CronPlugin` never constructed outside tests; `phoenix-workflow` has no dependents/registration. | Remove dead wrapper; gate orphan crate |
| PA-09 | Medium | `serve.rs:441-448`, `host-composition:584-591,703-713` | `MemoryService`, `Scheduler`, audit recorder constructed directly and again via plugin host. | Single construction path |
| PA-10 | Medium | root `Cargo.toml:26-29` | `code-mode` (Boa), `computer`, `multimodal` default-ON — standard build ships all. | Default off, explicit opt-in features |
| PA-11 | Medium-High | root `Cargo.toml:358` | `surrealdb` `kv-mem` enabled unconditionally even for ws-only deployments. | Move under `embedded-db` feature |
| PA-12 | Low | `docs/SAFE_TO_REMOVE_ANALYSIS.md:84` (was `SAFE_TO_REMOVE_ANALYSIS.md:82-85`) vs `javascript.rs:266`, `Cargo.toml:335` | Report says Boa `fuzz` safe to remove; source uses the fuzz-gated `instructions_remaining()`. | Do not remove; **doc corrected 2026-11-28** |
| PA-13 | Medium | `host-composition:985-1099` | Plugin classification via hard-coded IDs and `id.split('.').nth(2)`; unmatched plugins silently skipped. | Declarative manifest-based mounting |
| PA-14 | Low | duplicate-feature reports | Reports claim zero duplicates by hashing whole functions; blind to architectural duplication. | Add architectural reachability check |

**Required before sign-off:** PA-01, PA-02, PA-07, PA-10, PA-11 (duplication, persistence and weight).

### 3.4 Hardcoded values / config drift — 18 findings (6×P1, 9×P2, 3×P3)

**Verdict: NOT compliant with "no hardcoded anything."** No real secrets are committed (all secrets
are `env:`/`file:` references), and the primary `ports.rs` resolver is config-driven. But six
runtime fallbacks/owner/model/version duplicates and two installer scripts still embed
install-specific literals — exactly the values that break a second user's install.

| ID | Sev | file:line | Violation | Drift checker masks? |
|---|---|---|---|---|
| HC-01 | **P1** | `setup.sh:69,72,80,82,84,92` | Fixed `http://127.0.0.1:8181` for probes/announce/open; custom host/port users get false "backend down". | Yes (`^setup.sh$` allowlist) |
| HC-02 | **P1** | `surreal_sidecar.rs:8,147` | SurrealDB `4.0.1` duplicated in code + discovered path; `versions.json` edits ignored. | Yes |
| HC-03 | **P1** | `serve.rs:348,360`; `companies.rs:195`; `peer_network.rs:3634` | `"local-user"` hard-coded instead of `config/owner.json`; wrong owner/visibility for custom installs. | Yes |
| HC-04 | **P1** | `company_workforce.rs:561-566,630` | Literal model ids (`gemini-2.5-pro`, `claude-3-5-sonnet`, `gpt-4o`, `nemotron`) advertised/assigned even when not configured. | Yes |
| HC-05 | **P1** | `phoenix-durable-plugin/src/plugin.rs:63` | `ws://127.0.0.1:8000` bypasses configured Surreal endpoint. | Yes (allowlist) |
| HC-18 | **P1** | `check-endpoint-drift.ps1`, `hardcode-check.yml:45-50` | Checker has only 12 regexes, allowlists nearly everything, runs `-ReportOnly` + `continue-on-error` — it can never fail CI. Parity checker does no literal checks. | — (process gap) |
| HC-06 | P2 | `phoenix-surreal-engine/src/config.rs:150` | Default Surreal endpoint literal — second source of truth. | Yes |
| HC-07 | P2 | `phoenix-voice/src/lib.rs:11-12` | Voicebox host/port literals. | Yes |
| HC-08 | P2 | `scripts/qa-crud-smoke.ps1:10` | Only URL default; no `PHOENIX_URL`/host override unlike the other smoke scripts. | Yes |
| HC-09 | P2 | `scripts/tray.ps1:41` | Fallback host `127.0.0.1` not config-derived (QA-140 fixed Rust probes only). | Yes |
| HC-10 | P2 | `config/migrations/0001…0022` | `DEFAULT 'local-user'`/`'__legacy__'` in DDL are not substituted by `migrations.rs:143-144`. | Yes (`.surql` not scanned) |
| HC-11 | P2 | installers, `Cargo.toml:182`, release workflow | Repo slug `itsPremkumar/phoenix` hard-coded → forks download from wrong repo. | Yes |
| HC-12 | P2 | CI workflows, `frontend/package.json` | Tool versions drift from `config/versions.json`. | Yes |
| HC-13 | P2 | `phoenix.toml:3` vs `llm.yaml:14,60,84` | Two sources disagree on default model (`nemotron` vs `chat`/gpt-4o-mini). | Yes |
| HC-14 | P2 | `ops/onboard.rs:468-469,577` | Generated config embeds topology literals. | Yes |
| HC-15 | P3 | `config/lib.rs:6412,6420`, `cost.rs:59` | `tts-1`, `whisper-1`, `gpt-4o` heuristics in code. | Yes |
| HC-16 | P3 | `auth_smoke.ps1:41`, `setup.ps1:467` | Probe port 18181; token-shaped placeholder (not a real key). | Yes |
| HC-17 | P3 | multiple `#[cfg(test)]` files | Test-only topology literals; allowlist also hides future production copies in those files. | Yes |

**Secrets:** clean — all `sk-*`/token hits are redaction rules or test vectors; no real credential in
tracked source. Caveat: `store.rs:185-187` still parses literal passwords (none committed).

**Required before sign-off:** HC-01…HC-14 + make the drift gate blocking (HC-18); QA-119 stays open.

### 3.5 Agent reliability / error masking — 14 findings (4×P1 live, 1×P1 latent, 5×P2, 4×P3)

**Verified clean:** tool approval/resume fails closed (digest, timestamp, wall-clock budget, current
policy and argument schema re-validated; approval consumed atomically); main loop bounded
(`max_steps.clamp(1,200)`, stream deadline); no unbounded retry loop in the live path.

**Verdict: NOT reliable enough for unattended production.** Failures are at the data-honesty
boundary: whole feature surfaces fabricate empty results, SSE streams drop errors and close
silently, missing usage is coerced to zero tokens/zero cost, and literal confidence scores are
written as if measured.

| ID | Sev | file:line | Defect | Fix |
|---|---|---|---|---|
| AL-01 | **P1** | `ops_channels.rs:865-926`, `harness.rs:53-76,113-164` | Harness Lab runs/selections/lessons always empty while writes 500; UI says "no data", not "not implemented". | Real typed repo + migration, or honest 501 |
| AL-03 | **P1** | `runs_surface.rs:159-189` | `/api/runs/{id}/events/stream` drops transient DB errors — `retry:500` then clean EOF; cursor failure swallowed into `last_sent`. | Emit `event("error")` with last seq; do not infer caught-up |
| AL-04 | **P1** | `integrations/browser.rs:245-299` | Chat-events SSE collapses journal errors to generic "reconnect"; no deadline — wedged `running` run holds stream open forever. | Configurable stream deadline + error event with seq |
| AL-05 | **P1** | `phoenix-agent/lib.rs:7295` | Stream without usage chunk → `Usage::default()` → 0 tokens, `cost_micros:0` even if billed. | `Option<Usage>` + `usage_reported=false` marker |
| DL-02 | **P1 (latent)** | 142 `unavailable()` calls across `compat/store/*.rs` | Latent 500s / missing features; handlers hardcode 500 on facade errors. | Typed repos; until then central `Unavailable → 501` |
| AL-02 | P2 | `engines.rs:222-246`, `compat/store/memory.rs:385-389` | `GET /api/memory/extraction/health` 500; absent health → fabricated `captured:0,rejected:0`. | 501 mapping; nullable counts |
| AL-06 | P2 | `host-composition/usage.rs:42-44,49-73` | Unpriced usage persisted as `cost_micros:0`; sink failures only logged while turn reports success. | Nullable cost + `cost_is_estimated`; propagate failures |
| AL-07 | P2 | `phoenix-agent/lib.rs:4539,4540,4607,4608,4654,4655` | Literal `confidence:0.9/0.8`, `trust:0.5` written as measured scores. | Config/evidence or null + heuristic label |
| AL-08 | P2 | `phoenix-agent/lib.rs:3718` | `collect_subagent` on completed child with no output → `ok("")` presented as success. | Error when output missing |
| DL-01 | P2 | `scorecard.rs:34-88`, `lib.rs:5117-5126` | Missing judge dimensions invented as score 50, persisted with empty run id (opt-in, default off). | Require all scores or record `unscored` |
| AL-09 | P3 | `scoped.rs:257-263` | Wall-clock budget literals 900/1800 s; unattended runs can hang 15–30 min. | Config-driven, fail closed |
| DL-03 | P3 | `selfheal/mod.rs:54-65` | `catch_unwind().unwrap_or(None)` turns detector panic into "no anomaly", silently. | Log + non-silent action |
| DL-04 | P3 | `selfheal/repetition.rs:62-67` | `Retry` action has no attempt counter/bound (dormant). | Carry count, escalate after N |
| DL-05 | P3 | `apex.rs:502,731,811`, `brain.rs:249` | `unwrap_or(0.5)` confidence defaults presented as evidence. | Nullable + explicit basis |

**Required before sign-off:** AL-01, AL-03, AL-04, AL-05, DL-02, AL-02, AL-06, AL-07, AL-08.

### 3.6 Storage / database durability — 19 findings (12×P1, 6×P2, 1×P3)

**Verdict: NOT production-ready for months unattended.** Migration framework, checksum verification,
task-lease recovery and single-handle connection design are good foundations. But high-volume
tables have no retention, recovery state lives only in RAM, the WAL checkpoint action is an
`unavailable()` stub, health checks return green on timeout, audit events can be dropped after
restart, and restore does not validate namespace/owner or switch the active store. Multi-owner
deployments are unsafe until S-07/S-08/S-09 are fixed.

| ID | Sev | file:line | Defect | Fix |
|---|---|---|---|---|
| S-01 | **P1** | `0004_core.surql:377,488,724,1067…`; `0001_base.surql:35` | No TTL/pruning on message, agent_message, audit_event, usage_record, run_event, task_event, workforce_event, ops_notification — unbounded growth over months. | Configurable retention + owner/created_at indexes |
| S-02 | **P1** | `supervisor/recovery.rs:211-231`, `facade/compat/store/mod.rs:280-282` | `checkpoint_database` always fails: `execute_statement("PRAGMA wal_checkpoint(TRUNCATE)")` hits `unavailable()` and is SQLite syntax, not SurrealQL. | Real engine checkpoint or remove the fake action |
| S-03 | **P1** | `persistence/checkpoint.rs`, `journal.rs`, `idempotency.rs` | Checkpoint/journal/idempotency state is in-memory `HashMap`/`Vec`; lost on restart → side effects retried. | Persist in SurrealDB keyed by owner/run |
| S-04 | **P1** | `surreal-engine/connection/mod.rs:911-932` | `health_check` maps `tokio::time::timeout` elapsed to `Ok(())` — DB query hangs 500 ms and health says OK. | Return `PhoenixError::Storage` on timeout |
| S-05 | **P1** | `surreal_sidecar.rs:61,79-95` | `reserve_loopback_port()` drops the listener (TOCTOU); readiness only checks TCP connect, not SurrealDB health → may talk to wrong listener. | Hold listener or verify engine marker |
| S-06 | **P1** | `audit_recorder.rs:38-47`, `audit_repository.rs:102-129`, `0004_core.surql:1094` | `source_sequence` from process-local atomic; after restart same `(source_id, seq)` is silently skipped by UNIQUE constraint. | Durable DB counter in same transaction |
| S-07 | **P1 multi-owner** | `audit_repository.rs:203-251`, contract `audit_repository.rs:5-16` | Audit reads have no owner parameter/filter — cross-tenant rows and cursor jumps. | Add owner to trait + queries + index |
| S-08 | **P1 multi-owner** | `group_graph_repository.rs:729-753,780-788` | Group message get/update/delete by `record_id` only — IDOR. | Scope by owner + group membership |
| S-09 | **P1 multi-owner** | `proactive_repository.rs:1282,1555` | Proactive sweeps consume `task_event` from all owners via one global cursor. | Owner filter/per-owner cursor |
| S-10 | **P1** | `engine/connection/mod.rs:369-372,520-578` | Changing `owner.json` after first boot leaves existing rows under old owner; repair marker is one-shot global and hardcodes `local-user`. | Store configured owner; refuse/repair on mismatch |
| S-11 | **P1** | `backup/mod.rs:183-200,280-299`, `backup.rs:68-79` | Restore reports success but active server still uses old DB; manifest ns/db/owner discarded; wrong-namespace manifest passes health check with empty data. | Validate manifest; refuse active target; atomic switch |
| S-13 | **P1/P2** | `connection/mod.rs:854-879`, `audit_repository.rs:108-199` | No retry on write/transaction conflicts under burst load; audit recorder swallows failures. | Bounded retry on retryable conflicts |
| S-12 | P2 | `backup/mod.rs:100-104,119-151` | Online `db.export()` with no quiesce/checkpoint → torn snapshot; checksum only proves post-hash integrity. | Consistent export path + restore verification |
| S-14 | P2 | `usage_repository.rs:195-199`, `api-core/usage.rs:55` | `/api/usage/dashboard` may fetch 500×100,000 messages into memory. | Aggregate in SurrealQL or clamp |
| S-15 | P2 | `0004_core.surql:396-398,502-503,1092-1094` | Hot query indexes not owner-leading; p99 degrades as rows grow. | Add `(owner_id, …)` indexes |
| S-16 | P2/P3 | `execution_schema.rs:1-91`, `0019_execution.surql`, `backup/mod.rs:188` | Two DDL sources of truth; `SCHEMA_REVISION` permanently 1 → backup compatibility never rejects drift. | Generate from migration; bump revision |
| S-18 | P2 | `scripts/backup-db.ps1:47,57` | DB password in process command line. | Env var / ACL temp file |
| S-19 | P2 | backup script manual only; `recovery.rs:16-29` | No scheduled backup, rotation or restore drill. | Scheduled verified backup + periodic restore test |
| S-17 | P3 | `seed/import.ps1:67-79` | Re-applying seeds on every launcher start overwrites operator edits; predictable temp path. | Import only when empty / versioned records |

**Required before sign-off:** S-01…S-11, S-13, plus a 30–90 day soak with row-count, WAL-size,
p99-latency and backup-restore evidence.

### 3.7 Frontend / unattended UX — 14 findings (5×P1, 6×P2, 3×P3)

**Verdict: NOT production-ready for long-running end-user use.** Most sections have unusually
thorough honesty plumbing (tri-state probes, error boundaries, honest tool status, deep links,
CSRF-cookie auth, bounded SSE rejoin). The blockers are systemic: a dead dev-server fallback,
expired sessions mislabeled as permission errors, preference reads/writes that swallow failures
or confirm success too early, and an in-memory archive that grows without bound while E2E asserts
a non-existent IndexedDB implementation.

| ID | Sev | file:line | Defect | Fix |
|---|---|---|---|---|
| FE-01 | **P1** | `phoenix-api/lib.rs:531-539,1198-1238` | With no `index.html`, server still starts "healthy" and `/` 307s to a dev server at :3000; `/bots/*` 404s. | Fail startup or serve diagnostic HTML; add frontend dir to doctor |
| FE-02 | **P1** | `BrowserSessionGate.tsx:37-49`, `http.ts:63-72` | Session never revalidated after hours; expired session shown as "needs different permissions"; no global 401 interceptor. | Revalidate on visibility/401; split 401 vs 403 |
| FE-03 | **P1** | `preferences.ts:46-57,91-103`, `ThemeController.tsx:25-35` | Backend 500 silently resets theme/density/model/reasoning/soul to defaults on reload. | Tri-state reads; keep UI state on failure |
| FE-04 | **P1** | `operator.ts:163-170`, `SettingsSection.tsx:210-218`, 12+ fire-and-forget writes | UI announces success before server confirms; failed writes silent. | Await writes; per-write error state; rollback |
| FE-05 | **P1** | `history-store.ts:28,150-158,197-205`, `ChatView.tsx:592-664` | Uncapped in-memory archive; every reload re-archives all threads/messages; no IndexedDB despite name. | IndexedDB + cap/TTL + eviction |
| FE-06 | P2 | `e2e/runtime.spec.mjs:262-264`, `package.json:18,22,24` | E2E asserts IndexedDB archives that do not exist; `pnpm verify` excludes e2e, so CI can be green with broken E2E. | Align test with implementation; gate E2E |
| FE-07 | P2 | `ChatView.tsx:1639-1648,1779-1783` | One failed bootstrap read hides entire workspace via `Promise.all`. | `allSettled` + per-surface errors |
| FE-08 | P2 | `ChatView.tsx:1774-1776`, `commands.ts:19-49` | `/` palette silently shows zero commands when registry is down. | Error state, not empty |
| FE-09 | P2 | `comm.ts:791-806`, `kanban.ts:593-603`, `groups-profile.ts:310-332` | SSE subscriptions have no status/backoff/resync; UI claims live after disconnect. | Status flags + bounded backoff + refetch |
| FE-10 | P2 | `phoenix/sse.ts:160-178` | Malformed runtime frame dropped silently; terminal outcome may be missing. | Emit disclosure/gap frame |
| FE-12 | P2/P3 | `frontend.rs:27-49` | Non-hashed root assets get no cache policy; reused filenames could serve stale UI for a year. | Explicit no-cache, hash verification |
| FE-11 | P3 | `SettingsSection.tsx:232-235` etc. | Uncleaned notice timers; newer notice extinguished early; setState after unmount. | Owned/cancelled timer |
| FE-13 | P3 | `phoenix-api/lib.rs:528-540` | Static shell unauthenticated by design; unknown `/api/*` returns 404 not 401 with auth on. | Document; prefer 401 |
| FE-14 | P3 | `ChatView.tsx:34`, `SettingsSection.tsx:225-227` | Dead imports/state advertised but unused. | Remove or wire |

**Required before sign-off:** FE-01 through FE-05, plus FE-06 gate correction.

---

## 4. Consolidated priority list

### P0 — blocks any claim of always-on autonomy (fix first)
| ID | Owner | One-line fix |
|---|---|---|
| AUTO-01 | `phoenix-ticket-worker` + `serve.rs` | Replace always-refusing verifier with real durable-receipt verification; run the agent turn |
| AUTO-02 | `phoenix-orchestrator` | Worker uses child cancellation token; transient claim error backs off instead of cancelling the server |
| AUTO-03 | `phoenix-supervisor` + goal engine | Auto-release kill switch after healthy cooldown, with audit event and health signal |

### P1 — required before production sign-off (40 total; highest impact first)
| Theme | IDs | Fix theme |
|---|---|---|
| Durability & isolation | S-01…S-11, S-13 | Retention, persistent recovery state, real checkpoint, DB-timeout failure, owner-scoped queries, conflict retry, restore validation |
| Live data honesty | AL-01, AL-03, AL-04, AL-05, DL-02, AL-06, AL-07, AL-08 | Honest 501 vs fake empty; SSE error events + deadlines; nullable usage/cost; evidence-based confidence |
| Autonomy wiring | AUTO-04…AUTO-11 | Compile selfheal; supervise autopilot; probe only the job's provider; real outcomes; valid evolution model; superagent checks |
| Frontend long-session | FE-01…FE-05 | No dead dev-server fallback; session revalidation; tri-state prefs; confirmed writes; bounded IndexedDB archive |
| Service lifecycle | SL-01, SL-07 | Size-gated log rotation; boot/session-0 activation path (or documented auto-logon prerequisite) |
| Hardcoding | HC-01…HC-14, HC-18 | Config-derived setup/sidecar/owner/model/version; blocking drift gate |
| Plugin duplication | PA-01, PA-02 | One canonical card store; persistent plugin state store |

### P2 — fix in the first hardening cycle (52 total)
SL-02…SL-16, HC-06…HC-14, PA-03…PA-11/PA-13, AL-02/06/07/08/DL-01, S-12/14/15/16/18/19,
FE-06…FE-10/FE-12, AUTO-12…AUTO-16.

### P3 — cleanup / reporting (19 total)
SL-14/16, HC-15…HC-17, PA-04/12/14, AL-09/DL-03/04/05, S-17, FE-11/13/14, AUTO-17…AUTO-19.

### Build/process gate (not a code finding)
G-H: complete `cargo build -p phoenix-cli -j 1` on a ≥16 GB machine, install it, restart the
service/tray, and re-run the verified checks against the new binary. Without this, none of the
reviewed fixes (including the P0s) are live.

---

## 5. Production-readiness gates

| Gate | Requirement | Status | Evidence |
|---|---|---|---|
| G-A | No P0/P1 defects open | **FAIL** | 3×P0, 40×P1 from this audit |
| G-B | All config-driven, no hardcoding | **FAIL** | HC-01…HC-14, HC-18 (non-blocking drift checker) |
| G-C | Always-on lifecycle survives months unattended | **FAIL** | SL-01/03/04/05/06/07/13; no soak test |
| G-D | Autonomous features run to terminal states | **FAIL** | AUTO-01/02/03 + AUTO-04…AUTO-11 |
| G-E | Plugin-based, no duplicates, lightweight | **FAIL** | PA-01/02/07/10/11 |
| G-F | Data durable, bounded growth, idempotent | **FAIL** | S-01…S-11, S-13; migrations framework itself is sound |
| G-G | Frontend honest and stable in long sessions | **FAIL** | FE-01…FE-05 |
| G-H | Installed binary built from reviewed source | **FAIL** | Full build blocked by 6 GB machine; source compiles (`cargo check` exit 0) |

---

## 6. Verdict & sign-off

### What IS production-grade today
- The **agent loop** is bounded and approval-safe: step/time caps, digest+timestamp+policy+schema
  re-validation of approvals, atomic approval consumption, no unbounded retry loop (AL audit).
- The **plugin kernel** has real lifecycle management: dependency ordering, grant checks, panic
  isolation, rollback, release of effects/seams/listeners, bounded health checks and explicit
  shutdown (PA audit).
- The **migration framework** is checksummed, ordered, drift-checked and applied once with
  retryable DDL conflicts; task-lease recovery exists (S audit).
- Most **UI sections** use tri-state probes, honest tool statuses, error boundaries and deep links
  (FE audit).
- Live verification on this machine: service, tray, DB, browser, agent turn, bot lifecycle,
  web search/extract, 3129/3129 frontend tests, `cargo check` exit 0.

### What is NOT production-ready
Every gate G-A…G-H currently FAILS. Phoenix today is a **supervised interactive agent with a
stable-looking shell**, not a months-long unattended proactive system. The three P0 autonomy
wiring defects alone disqualify it; the storage layer would degrade silently over weeks; hardcoding
and a non-blocking drift gate mean a second user's install can break in basic ways; and the
reviewed source is not the binary actually running.

### Sign-off conditions (all required)
1. Fix all 3 P0s and 40 P1s, each with a regression test.
2. Make the drift gate blocking and clear HC-01…HC-14.
3. Complete a full build/install on a ≥16 GB machine and re-run the live verification battery.
4. Run a 30–90 day soak with injected DB/provider failures, tracking row counts, WAL size,
   p99 latency, audit/cost honesty, backup/restore drills, and log-disk bounds.
5. Obtain an explicit product decision: per-user logon app or true session-0 always-on service
   (SL-07). Without it, "months without human involvement" is impossible across reboots.

**Signed off:** no (audit date 2026-11-27). Re-audit required after the above.

**Remediation:** see `PRODUCTION_REMEDIATION_PLAN.md` for the dependency-ordered wave plan,
per-finding fix designs, regression tests, gates, build-install gate and 30–90 day soak protocol.

---

## 7. Implementation pass (7 parallel agents, 2026-11-27)

All seven implementation agents completed. Parent integrated cross-scope patches (serve.rs usage
sink + persistence + owner literals, model fallbacks, frontend missing-dist path, CLI feature
defaults, eval model, catch-up grace, probe port/token placeholders, installer slug, seed marker,
transaction retry ownership fix). Status by domain:

| Domain | Fixed | Partial / deferred |
|---|---|---|
| Service lifecycle | AUTO-03, SL-01/02/03/04/05/06/08/13/14/15/16, HC-09 | SL-07 (SYSTEM task implemented; out-of-box scope still user), SL-11 (documented not gated), SL-12 (supervisor side; sidecar marker pending) |
| Honesty / selfheal | AL-02/03/05/06/07/08/09, AUTO-04, DL-01/02/03/04 | **AL-01 (honest 501 at `phoenix-api-evolution/src/evolution/harness.rs:68-82`, NOT a typed repo — corrected in §8)**, AL-04 (no deadline evidence found), DL-05 (confidence defaults) |
| Plugins | PA-02/03/04/05/06/07/08/13 | PA-01 (automation card path), PA-09/10/11 (cross-scope), **PA-14 (checker was self-fulfilling; corrected in §8)** |
| Storage | S-01/02/04/06/10/11/14/15/18, S-17 (parent) | S-03/07/08/09/12/13/16/19 (owner-scoped call sites, quiesced export, durable counters wired partially) |
| Hardcoding | HC-01/02/05/06/07/08/12/13/14/15, HC-04/16 (parent) | HC-03/10/11/17 (duplicate resolvers, some allowlisted literals), **HC-18 (CI is blocking, but allowlists are file-wide and can still mask a new literal — corrected in §8)** |
| Frontend | FE-02/03/04/05/06/07/08/09/10/11/12/14, FE-01 (parent) | FE-13 (documented boundary; 401 preference not implemented) |
| Autonomy | AUTO-01/02/05/06/08/09/11/12/13/14/17/19, AUTO-10 (parent config) | AUTO-15 (needs policy-gated auto-review), AUTO-16 (evolution scheduler), AUTO-18 (parent: grace applied) |

**Validation after integration:** frontend `tsc` exit 0, 3145/3145 unit tests pass;
`cargo check -p phoenix-cli -j 1` **exit 0** (6m 46s) after parent fixed 12 agent-introduced
compile errors (transaction ownership, `Debug` derive, moved values, nested `Option`s, `PathBuf`
formatting, missing `serde_json` dep, stale `maybe_review_completed_turn` signature, launcher
`Option`s, borrow-after-move in static-file handler). Endpoint/parity drift checks exit 0,

`git diff --check` clean. **Re-audit 2026-11-28:** no completed `cargo build`/install evidence was
found in the repository or docs (the "now running" build was never recorded as finished), so
G-H remains FAIL. Do not read the previous sentence as a completed gate.

**AI-agent behavior checks (installed binary):** default/alias/override turns, web_extract,
natural-language `tool_search`, resume, and SSE transcript render all returned correct results
with exit 0. Remaining source-side gaps (usage nullable types, partial owner scoping) are in the
new binary currently building, not in this installed one.

**Remaining honest blockers:** the build/install gate, a handful of partial owner-scope call sites,
nullable usage/cost types, SYSTEM-scope default decision, and the 30–90 day soak. This pass did
**not** convert all 114 findings to fixed; it materially reduced the P0/P1 set and must be
re-audited after central validation.

---

## 8. Adversarial QA-gate re-check (2026-11-28)

Method: for each gate, ask "what would have to be true for this gate to pass while the product is
broken?" Then reproduce from the checked-in evidence. Severity of a gate defect is at least the
severity of the finding it was supposed to catch.

| # | Gate | How it passed while broken | Fix / current state |
|---|---|---|---|
| 1 | PA-14 `scripts/qa-plugin-reachability.ps1` | The scanner scanned its **own output** (`config/qa/plugin-reachability.json`) as a config call-site source. Every plugin id appears in that report, so all 85 definitions had an "explicit consumer" pointing at their own report line: `85 reachable / 0 unreachable`. The three workspace-wide `runtime_seams` booleans also granted every plugin with any tool/service/route a free consumer. Unresolved registration sites were explicitly "not a hard failure". | **FIXED** (script only): report excluded at `scripts/qa-plugin-reachability.ps1:147-154`; seams are informational at `:431-444`; unresolved sites fail at `:480-487`. Re-running against a temp root now yields `18 registered, 7 reachable, 78 unreachable, 12 unresolved` and a non-zero exit. The gate is meaningful; the underlying dead-plugin debt (PA-05/PA-14) is **NOT fixed** — 78 plugin definitions have no real consumer. |
| 2 | QA-117 `scripts/check-parity-drift.ps1` | CI runs `./scripts/check-parity-drift.ps1 -ReportOnly` (`.github/workflows/production-verification.yml:75`). The script used to `exit 0` whenever `-ReportOnly` was set (old `:59`), and split-crate mode only checked that a file *existed* — an emptied route module was "resolved". Zero re-exports also reported green. | **FIXED** (script only): `-ReportOnly` is now display-only and `-AllowDrift` is the explicit waiver (`:14-15`, `:90-96`); candidate modules must contain real Rust items (`:32-38`, `:52`, `:74`); zero re-exports fail (`:63`). Current tree: 30 re-exports / 0 unresolved, exit 0. The CI step name/comment still says "non-blocking" — see out-of-scope snippet below. |
| 3 | QA CRUD smoke `scripts/qa-crud-smoke.ps1` | A refused connection produced `status=0` with an error that did not match `timeout`; `bug` was false, so the gate reported green against a **dead server**. Empty 200 bodies were recorded but never flagged despite the script's own contract. An empty/stale manifest meant zero requests and a green run. | **FIXED**: no-response, empty-JSON-body on 2xx writes, and empty manifests now fail (`:44-55`, `:79-83`). |
| 4 | HC-18 `scripts/check-endpoint-drift.ps1` | Files over 2 MB were skipped entirely, so a planted literal in a large file was invisible. Allowlists are still **file-wide**: once a path is allowlisted, any number of new literals in that file pass; many entries are marked `cross-scope: … patch pending`, i.e. known live drift. | **PARTIAL**: large-file masking fixed (`:163-189`). File-wide allowlists remain — the gate still cannot distinguish the reviewed literal from a new one in the same file. CI itself is blocking (`hardcode-check.yml:63`, no `-ReportOnly`/`continue-on-error`), so the old "can never fail CI" claim is now false. |
| 5 | Arch gates `tests/{crates,integration}/phoenix-arch-tests/gates.rs` | The gates assert declarative baselines, but `crates/kernel/phoenix-arch-tests/` contains only empty `baselines/`/`tests/` dirs: no `Cargo.toml`, no `src/`, and no workspace member. These files are never compiled or run. Of 841 tracked files under `tests/`, only two are wired into Cargo targets (`phoenix-storage-surrealdb/Cargo.toml:12-23`). `g12_every_shared_name_has_a_decision` also built its expected baseline from current findings and discarded it (`let _ = baseline;`), so deleting a decision from the recorded baseline could never fail. | **BLOCKED** (needs source/manifest outside this scope). Tautology corrected in-file (`tests/integration/phoenix-arch-tests/gates.rs:213-224`); both files now carry a "not wired" warning. Treat all claims of "engineering gates green" as unverified until the crate exists. |
| 6 | AL-01 status in §7 | §7 listed AL-01 as FIXED. Current `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs:68-82` returns `unimplemented_response(...)` for runs/selections/lessons — an honest 501, not the required typed repository. | **Corrected above:** AL-01 is PARTIAL (honest 501 only). No regression test for a real repo exists. |
| 7 | PA-12 `docs/SAFE_TO_REMOVE_ANALYSIS.md` | Document said the Boa `fuzz` feature had no fuzz-specific API usage; `crates/plugins/tools/phoenix-code-mode/src/javascript.rs:266` calls `.instructions_remaining()` and `Cargo.toml:335` enables `fuzz`. | **FIXED** in doc (`docs/SAFE_TO_REMOVE_ANALYSIS.md:84`, `:112`). Removing `fuzz` would break the build. |

**Negative controls (added):** `tests/qa-gates/gate_self_test.ps1` builds a throwaway parity tree with
an empty route module and points the CRUD smoke at a closed loopback port, then asserts both gates
exit non-zero and that the smoke reports the bug. Verified locally: 4/4 cases pass, so the two
hardened gates are demonstrably capable of failing. The self-test is not yet wired into CI.

**Out-of-scope snippets for the parent (not applied here):**
- `.github/workflows/production-verification.yml:74-76` — rename the step from "Report parity mirror drift (non-blocking)" to "Assert parity route drift (blocking)" and drop `-ReportOnly` so the intent matches the new script behaviour. Current script text: `run: ./scripts/check-parity-drift.ps1 -ReportOnly`. Add a step running `powershell -ExecutionPolicy Bypass -File tests/qa-gates/gate_self_test.ps1` so a gate that has gone soft fails the job.
- `Cargo.toml` / `crates/kernel/phoenix-arch-tests/` — add a `phoenix-arch-tests` workspace member with a `src/lib.rs` implementing the `boundaries`, `composition`, `sources`, `panics`, `affected` and `gates` modules imported by the two gates files, plus the empty baseline files they read. Without this, `cargo test --workspace` never runs these gates.
- `tests/**` wiring — 839 of 841 tracked test files are inert; add `[[test]]` entries (as done for `phoenix-storage-surrealdb`) or `#[path]` includes only after each file is confirmed to compile against current APIs.
- `scripts/check-endpoint-drift.ps1` allowlists — replace file-wide `Allow` regexes with exact `(file, literal)` pairs so a new literal in an allowlisted file fails; requires source fixes for the `cross-scope: … patch pending` entries first.
- Regression coverage for AUTO-01/02/03 currently lives in source-inline `#[cfg(test)]` modules (`report_verification.rs:462-500`, `orchestrator/lib.rs:2263`, `supervisor.rs:790-830`), not in wired `tests/**` files. Add wired integration tests when the `tests/**` wiring above is restored.

**Net result:** the three P0 product fixes are present in source, but the QA apparatus that claimed
to protect them was largely decorative. After this pass the reachability and parity gates can fail,
and the CRUD smoke can detect a down server; the dead arch-test suite, stale manifest freshness and
file-wide hardcode allowlists remain open. G-A…G-H are unchanged: no completed build/install
evidence, no soak, and 78 plugins with no consumer.

---

## 9. Current disposition — duplication consolidation reconciliation (2026-11-28)

> This section supersedes the point-in-time status claims in §5–§8 where those predate the
> consolidation commits. It is a cross-reference, **not** a new audit. `docs/STATUS.md` remains
> the only current-status source; it is regenerated in `partial-fallback` mode from
> `config/qa/status.json` (no cargo metadata), so its zeros are "not parsed", not "clean".

**Plan of record:** `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`, added by commit `0776992`
(roadmap §4 W0–W6, progress tracker §7). The §7 checkboxes are stale: W0–W3 have landed in the
commits below.

| Wave (master plan §4) | Status | Commit evidence |
|---|---|---|
| W0 governance / status layer | **FIXED** | `e8b0a5f` (DELETE GATE + generated status layer), `133dd5e` (gate self-test, waiver registry), `0776992` (QA ledgers), `25167d9` (arch-test harness restored and wired at `Cargo.toml:95-97`, exact `(file, literal)` drift allowlists, honest reachability classification) |
| W1 additive shims + characterization | **FIXED** | `fe997ca` (scheduler feature kernel), `99f8a15` (config `DiscoveryPolicy`), `356855a` (work policy hooks), `dc86780` (`ErrorProfile`), `fcd9cb0` (frontend transport options), `6cea256` (canonical event/usage/cost + ACP core types) |
| W2 low-risk cutovers | **FIXED** | `8884078` (single parity helper), `b211075` (frontend transport/helpers/formatters/SSE), `079fec7` (config discovery, defaults parity, generated schema, toolchain pin), `0776992` (formatter routing) |
| W3 scheduler + work execution | **FIXED** | `f09033f` (scheduler backoff facade + equivalence tests), `f21139a` (policy hooks + `ClaimService`), `cc4ab2b` (`CancelWait::default`) |
| W4 storage | **PARTIAL** | `0fabb34` (stage migrations 0026–0029), `35d15f3` (opt-in attested staged migrations, fail-closed verification), `8ce0c53` (backup attestation, conflict-safe commits), `898fd29` + `83719f1` (admin-only unscoped group graph, owner-scoped call sites), `82ee8dd` (canonical DTO adapters, durable projection, audit detail), `bd112f3` (lockfile edges). Cutover itself is still gated off — see below. |

**Corrections to stale §8 gate dispositions (evidence, not a re-audit):**
- §8 item 5, arch gates **BLOCKED → FIXED**: `25167d9` added `crates/kernel/phoenix-arch-tests/` as a
  real workspace member and wired the `tests/{crates,integration}/phoenix-arch-tests/gates.rs` targets
  (`Cargo.toml:95-97`). The "gates never compiled" claim is obsolete.
- §8 item 4, HC-18 file-wide allowlists **PARTIAL → FIXED for that half**: `25167d9` replaced them
  with exact `(file, literal)` pairs in `scripts/check-endpoint-drift.ps1` ("no gate weakened").
- §8 item 1, "78 plugin definitions with no consumer" is superseded by the honest classification in
  `25167d9`: `config/qa/plugin-reachability.json` now reports 85 definitions, 18 registered,
  13 reachable, **12 unreachable**, 57 library-only, 3 family-template, 12 unresolved registration
  sites. The 12 unresolved sites and 12 unreachable definitions are still open work, not a green gate.
- None of the above constitutes build, install, activation or runtime evidence.

**Genuinely open — do not mark done:**
- **OPEN — W4 storage cutover / staged migrations opt-in not enabled by default.** Migrations
  `config/migrations/0026_project_unification.surql` … `0029_canonical_dto_fields.surql` are staged
  and inert unless `PHOENIX_STORAGE_CONSOLIDATION=1`
  (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs:118-133`; enforced at
  `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:450,542`). Legacy
  `PHOENIX_CONSOLIDATION_WRITE_LEGACY` / `_READ_LEGACY` / `_ALLOW_UNSCOPED` default off
  (`migrations.rs:105-116`). No destructive `0030` migration is checked in, so master-plan §9.4
  phases 2–6 (backfill verify, dual-read diff, flip reads, stop legacy writes, drop old) are not done.
- **OPEN — mirror deletions are plan-only.** `config/qa/mirror-triage.json` and the hardened
  `scripts/qa-mirror-manifest.ps1` are evidence/planning artifacts from `a6d7465`;
  `config/qa/delete-gate-check-all.json:5-6` records `candidates: 0` / `failed_candidates: 0`.
  No S5 deletion packet has executed; no mirror has been removed.
- **OPEN — binary rebuild + live smoke (G-H).** No completed `cargo build -p phoenix-cli`, install,
  service/tray restart, binary-hash or re-verified live battery evidence exists. The P0/P1 source
  fixes and the consolidation commits are not known to be in the installed binary.
- **OPEN — 30–90 day soak.** No `config/qa/soak/<date>.json` artifacts; §6 sign-off condition 4 and
  the master-plan §4 soak stop-condition are unmet.
- **PARTIAL — generated status source.** `docs/STATUS.md` is a `partial-fallback` regeneration of
  `config/qa/status.json`; four BOM-prefixed machine reports carry `parse_error` and render as `{}`.
  The canonical seven unverified release gates live in `scripts/production-inventory.mjs:271-273`
  and are empty only in that fallback artifact.

**Net effect on gates:** W0–W3 consolidation is implemented in source; W4 is staged but not cut over.
G-A…G-H are **not** re-opened as green: build/install, soak, mirror deletions and the unresolved
reachability registrations keep production readiness unproven.
