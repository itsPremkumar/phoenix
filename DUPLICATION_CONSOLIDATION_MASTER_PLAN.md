> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Phoenix — Duplication Consolidation Master Plan

> Status: **PLAN OF RECORD — W0–W3 FIXED, W4 PARTIAL** (final update 2026-11-28).
> See `docs/STATUS.md` for the current machine-generated status.
> Source evidence: 8 read-only analysis agents (~85 findings, ~250 verified file:line copy-pairs),
> 6 design agents (capability matrices, cutover sequences, equivalence tests, deletion gates).
> Complementary audit docs: `docs/DUPLICATION_REMAINING_REPORT.md`, `docs/DUPLICATION_MERGE_PLAN.md`,
> `docs/DUPLICATE_FEATURES_REPORT.md`, `PRODUCTION_READINESS_AUDIT.md`.

---

## 0. Governing doctrine (non-negotiable)

1. **Never delete first.** Every consolidation is: characterize → add canonical → add adapters →
   prove equivalence → deprecate → shim → flag off → warn → delete.
2. **No behavior deletion.** Every distinct status code, JSON field, error sentence, timeout,
   reconnect policy, cron grammar extension, WIP rule, catch-up default, backoff curve, dead-letter
   threshold, owner scope and formatter fallback becomes a **named option/feature** on the canonical
   surface or an explicitly exempted plugin-local adapter.
3. **Pick the richest implementation** as canonical; port the others' unique functions into it.
4. **Old paths keep compiling.** Re-export shims and adapter traits remain until full cutover.
5. **Dual-run before cutover** for high-risk domains (storage writes, billing/usage, schedulers,
   auth): shadow both implementations and compare effects.
6. **Automated DELETE GATE.** A candidate is removable only with a signed evidence packet:
   capability matrix, equivalence tests green, zero live call sites, zero registrations, zero
   dependency edges, plugin-format ledger unchanged or migrated, runtime smoke, rollback tag.
7. **Plugin format preserved.** The canonical feature stays a plugin with its ID, router, health
   check, tools, services and activation. Deleted versions become thin compatibility re-exports.
8. **One gate, one owner, blocking.** No `ReportOnly` duplicates, no `continue-on-error`. Every
   gate change requires a negative-control test proving the gate can fail.

---

## 1. Master inventory — canonical targets

| # | Family (duplicates) | Canonical target | Unique behaviors preserved as |
|---|---|---|---|
| 1 | 4 cron parsers, 6 tick loops, 6 backoffs, 5 terminal models | `phoenix-scheduler` + `SchedulerPlugin` (`phoenix.orchestration.scheduler`) | `SchedulerFeature` trait; `ClaimPolicy`, `BackoffPolicy`, `TerminalPolicy`, `ManualMode`; both plugin IDs + both route prefixes |
| 2 | 2 card stores / write paths, 2 execution cores, 3 worker loops, 4 recovery machines, 4 claim sites, 2 effect ledgers, 2 kill switches, 3 breakers, 6 health detectors | `KanbanService` + `execute_verified_claim_inner` + new `ClaimService` + `RecoveryPolicy` + `EffectsRepository` + `HealthPolicy` | `StorePolicyHooks`, `EventKindAdapter`, `LegacyCardIdAdapter`, `ExecutionHooks`, `RecoveryPolicy`, `SwitchPolicy`, named health probes |
| 3 | 2 complete LLM provider stacks (OpenAI/Anthropic/Google), 2 ACP stacks, 6 usage parsers, 3 OAuth token extractors, 2 callback skeletons, 3 AgentCards | `phoenix-model-providers` adapters + `phoenix-acp` protocol core; `AgentCard::v1/legacy/peer` | thin `Provider` compatibility impls; `usage_has_any_field` + `reported_total_or_sum` helpers; `validate_token_response`; `cardProfile` |
| 4 | 2 project table families, 2 audit append paths, unscoped/owner query pairs, 3 RecallQuery/2 RecallHit, 5 owner literals/2 resolvers, 5 conflict classifiers, 3 checkpoints, 2 cursors, 2 BackupManifest | `phoenix_project_*` tables, owner-scoped `AuditRepository`, `*_for_owner` queries, `HashingEmbedding`-style canonical repos, `configured_owner()`, one `ConflictPolicy`, one `BackupManifest` | one-shot checksummed migrations, dual-read/write window, per-owner cursor, attestation states, `LegacyCardId`-style adapters |
| 5 | 3 `parity_helpers`, 6 error mappers, duplicate auth helpers, dead plugin router, 5 SSE contracts, 17 duplicate literal routes, 3 AgentCards | `phoenix-api-shared-helpers::parity_helpers`, `kernel::phoenix_error`, kernel auth helpers, plugin-owned routers, `sse-channel.ts` + `sse.ts` frame codec, route registry | `ErrorProfile`, `ResponseProfile`, `PermissionOptions`, `SseContract`, `RouteEntry`, `cardProfile`; complementary-method routes stay legal |
| 6 | 5 config resolvers, 3 validators, 201 default pairs, 5 URL resolvers, toolchain pins, 3 fetch wrappers, 5 SSE loops, 3 thread stores, 21 opt helpers, 10 formatters, 6 fetch mocks | `phoenix-config` one `DiscoveryPolicy` + generated validator; `api-client.ts`, `sse-channel.ts`, `time.ts`, `api-envelope.ts` | `DiscoveryKind`, `DiscoveryPolicy`, generated CI/Python validators from Rust schema, `timeoutMs`, `errorText`, `retry`, `reconnect`, `fallback`, `coerce` |
| 7 | 573 stale mirrors, 3 contradictory status docs, duplicate CI gates, 8 orphan crates, reachability debt, PA-10 feature defaults | `config/qa/status.json` → generated `docs/STATUS.md`; `qa-delete-gate.ps1`; one blocking invocation per gate | five-stage removal S0–S5, mirror triage M1–M5, plugin-format ledger, waiver registry |

---

## 2. DELETE GATE protocol

### 2.1 Evidence packet (`config/qa/delete-gate/<candidate-id>.json`)

Mandatory fields: classification (`LIVE|LIBRARY_ONLY|FAMILY_TEMPLATE|DORMANT|MIRROR`),
replacement, capability matrix (signed by candidate owner + replacement owner + gate maintainer),
equivalence test command + exit code, call-site count, registrations list, reverse dependency edges,
test wiring, symbol usage counts (prod vs test vs mirror), route ledger before/after diff, runtime
smoke result, plugin-format delta, stages, rollback tag, decision.

### 2.2 Deterministic decision rule

| Condition | Decision |
|---|---|
| Any capability row UNCOVERED, tests red, call sites/registrations/edges non-empty, smoke failed | **KEEP / STAGE** |
| All green, DORMANT/LIBRARY_ONLY, no plugin-format delta | **DELETE** |
| Plugin-format delta with migration note + alias route + smoke green | **DELETE (staged)** |
| Mirror with unique wired tests | **REGENERATE then delete mirror** |
| Evidence impossible (blind spot) | **KEEP**; blind spot becomes tracked gate defect |

### 2.3 Staged removal (one candidate per PR, one stage per commit)

| Stage | Content | Gate | Rollback |
|---|---|---|---|
| S0 | cfg-gate heavy features (unblocks PA-10 lean defaults) | workspace check/test, lean feature matrix | revert (additive) |
| S1 | `#[deprecated]` + `docs/PLUGIN_MIGRATIONS.md` note | full packet = STAGE, route ledger unchanged | revert |
| S2 | replace implementation with `pub use` shim | equivalence tests through shim | revert |
| S3 | feature flag default off; shim behind `legacy-<x>` | lean build + runtime smoke | revert |
| S4 | shim warns on first use; keep one release | warning test + usage trend | revert |
| S5 | delete shim + member entries; regenerate reports | full DELETE packet | revert to shim commit |

**Never delete a schema, route, or ID prefix in the same commit that changes a write path.**

---

## 3. Domain plans

### 3.1 Scheduler — one plugin, all features (canonical `phoenix-scheduler`)

Inventory: parsers `scheduler-cron/cron/mod.rs:117`, `scheduler/schedule.rs:45`,
`automations/cron.rs:56`, `automations/schedule.rs:108`; loops `orchestrator/scheduler.rs:75`,
`control_plane.rs:391`, `automations/service.rs:417`, `scheduler/lib.rs:173`,
`goal_engine/mod.rs:238`, `cron_tool.rs:373`; backoffs B1–B6; terminal E1–E5.

Canonical internal architecture (additive):
```
phoenix-scheduler/src/
  kernel/{schedule,evaluate,dispatch,retry,terminal,supervisor,job,features}.rs
  plugin.rs      ONE plugin (canonical ID); legacy AutomationPlugin ID alias
  router.rs      merged router (legacy paths preserved)
  schedule.rs    facade -> kernel (P2 API)
  automations/*  facades -> kernel (P3/P4/L3 API)
```
`SchedulerFeature` trait carries `parse`, `validate`, `next_after`, `previous_at_or_before`,
`stagger_window`, `before_claim`, `before_run`, `after_run`, `retry_policy`, `terminal_policy`,
`health`, `routes`. Every unique behavior from P1–P4, L1–L6, B1–B6, E1–E5 is ported as a hook:
IANA/DST cron, seconds/`L`/`+` AND/0+7 Sunday, natural language/durations/ClockTime, catch-up
OFF+3600s vs ON+120s, claim batches 100/32/2, re-arm-before-execute, `run_now` re-arm + manual
bypass with `trigger="manual"`, exact backoff arithmetic preserved as enum variants, dead-letter
thresholds 10/5/3, SDK reversible-effect unwind.

Cutover phases 0–9 (characterization → kernel → facades → backoff/terminal enums → single dispatch
→ P1 absorption → L1/L2 shells → L5 loop → one plugin/compat IDs → deletion gates). Tag
`pre-scheduler-consolidation` at phase 0; `sched-phase-N` per phase.

Equivalence tests (concrete): `equiv_parser_p1_dst_spring_missing_hour`,
`equiv_parser_p3_seconds_and_l`, `equiv_catchup_off_skips_overdue`, `equiv_max_parallel_jobs_2_of_3`,
`equiv_phase_preserving_rearm`, `equiv_rearm_before_execute_qa122`, `equiv_run_now_manual_bypasses_receipt`,
`equiv_backoff_b1..b6`, `equiv_terminal_e1_ten_failures`, `equiv_terminal_e4_unwind_clean`,
`equiv_plugin_ids_both_registered`, `equiv_plugin_no_global_ticker`.

Deletion only after: full suite green, route smoke 8 legacy + 3 canonical routes, 24h soak with no
duplicate receipts/stale `next_run_at`. No persisted data migration in any phase.

### 3.2 Work execution — canonical cores with policy hooks

Canonical: `KanbanService` (`kanban_service.rs:69-771`), `execute_verified_claim_inner`
(`orchestrator/lib.rs:1274-1420`), new `ClaimService`, `goal_engine/supervise.rs:119-194` as pure
`RecoveryPolicy`, `EffectsRepository` as one effect ledger, fleet `KillSwitch` with estop as higher
priority, `PluginHealthChecker` + `HealthPolicy`.

Port obligations: WIP create/move checks (Done exempt, exclude self), dependency gate sets
(`Review|Testing|Approval|Done` vs all statuses), `UnknownBot` validation, `card-{seq}` read adapter,
dotted→snake event kind adapter, guardian/park, swarm settlement, lease-state recheck, 5s cancel
timeout vs unbounded, repair dedupe, auto-review opt-in/900s/2 attempts, effect status vocabulary
mapping (governance stub → durable), dead-letter thresholds, circuit-breaker scopes, named health
probes with original thresholds.

Cutover: 0 shadow counters → 1 adapters → 2 card store → 3 execution core → 4 claim service →
5 policy consolidation → 6 prune (30-day zero traffic).

Equivalence: `card_store_restart_preserves_cards_events_wip_recurring`,
`workspace_projection_rebuilds_read_only_from_store`, `cards_and_effects_are_owner_scoped`,
`wip_create_and_move_parity`, `dependency_gate_parity`, `event_kind_and_id_adapter_parity`,
`lease_expiry_fences_both_execution_cores`, `cancellation_request_stops_executor_without_retry`,
`guardian_rejection_parks_task`, `swarm_settlement_runs_once_after_claim`,
`auto_review_gate_and_budget_parity`, `dead_letter_record_recover_and_ledger_verdict`,
`cooldown_and_autodisable_parity`, `interrupted_effect_is_not_replayed`,
`health_probes_report_staleness_not_false_healthy`.

### 3.3 Providers / ACP / protocol surfaces

Canonical: `phoenix-model-providers` adapters + `phoenix-acp` protocol core.
- Keep both transports: stdio (`phoenix-cli/src/server/acp.rs`) and HTTP plugin (`phoenix-a2a` router).
- `phoenix-a2a` ACP types become a thin re-export of `phoenix-acp`; keep A2A-specific `AgentCard`
  wrapper. All 19 ACP methods preserved; `initialize` shape kept per transport via `cardProfile`.
- Shared helpers: `usage_has_any_field(&Value, &[&str])`, `reported_total_or_sum(total, parts)`
  with `>0` semantics; fix Mistral's missing `total_tokens` guard and Bedrock's absent guard;
  do NOT change provider-specific field lists or start-vs-delta semantics. Anthropic's duplicate
  `usage_reported = true` assignment factored into one helper.
- OAuth: `validate_token_response(json, label)` for Codex/Anthropic; xAI stays parameterized
  (refresh fallback + TTL default). Callback skeleton generic over port/path/messages; preserve
  `CallbackCode` shape differences and Anthropic's `error=` branch.
- AgentCard: wire canonical = A2A v1.0 (`supportedInterfaces`, camelCase `protocolVersion`);
  `AgentCard::v1/legacy/peer` constructors; dual-emit for one release with `?card=` selector.

### 3.4 Storage

Canonical per family: `phoenix_project_*` tables + one-shot checksummed data migration for
`project_*`; owner-scoped `misc-repos/.../audit_repository.rs` with the unscoped `core.rs:4822`
path delegating to it; `*_for_owner` variants required on traits; `memory-records` recall types
as canonical with `memory_substrate.rs` re-exporting; `migrations::{DEFAULT_LOCAL_OWNER,
DEFAULT_LEGACY_OWNER}` as the owner-literal source with `configured_owner()` used everywhere;
one `ConflictPolicy` (superset of 5 needle sets) in the engine; renamed `GitCheckpointStore` and
`WorkflowCheckpointStore` with `engine_checkpoint` distinct; `proactive_owner_cursor` only
(drop global cursor after dual-read window); `phoenix-storage-backup::BackupManifest` only with
the persistence endpoint delegating to it.

Migration method: dual-read/write window → backfill with row-count attestation → verify →
switch reads → drop old. Every migration is checksummed and auditable; drift never silently skipped.

Equivalence: two-owner isolation, audit cursor monotonicity, DDL checksum verification,
backup validate/restore round-trip, recall ranking parity, `git`/`workflow` checkpoint separation.

### 3.5 API / config / frontend

- `parity_helpers`: canonical = `phoenix-api-shared-helpers/src/parity_helpers.rs` (superset);
  kernel module becomes `pub use` facade; keep all 9 re-export paths and `require_ledger!`.
- Errors: `ErrorProfile {Main, RouteFamily, Graph, Parity, Browser, Autopilot, SurrealRequired}`;
  one `map_error_with`/`unavailable_with`; every current status/body/sentence preserved exactly;
  `{"detail"}` vs `{"error"}` never merged without dual-emission.
- Auth: kernel `require_permission` + `PermissionOptions` for the distinct 403 strings;
  `require_admin` stays plugin-local (exempt).
- Routes: registry over `register_required_route`; complementary methods legal; same
  `(mounted_prefix, method, path)` rejected. True same-method collisions (`/api/graph/*` ×8,
  `/api/checkpoints*` ×4, voice/autopilot/status/checkpoints) fixed only after consumer repoint.
- SSE: `SseContract` with reconnect policies `ExplicitBackoff(1000→30000,onReopen)`, `NativeAuto`,
  `FetchNoReconnect`, `RelayNoReconnect`, `HeaderlessFetch` (header-bearing exception documented).
- Config: `DiscoveryPolicy` with named tiers; one Rust validator schema generating CI Node and
  Python validators; toolchain pin unified from `config/versions.json`; defaults parity upgraded
  from key names to **values** (~201 pairs); 5 script URL resolvers become thin adapters.
- Frontend: `createApiClient({timeoutMs, errorText, retry, onSessionExpired})`; `http.ts` 60s and
  `api.ts` 30s/32s become configured instances with identical sentences; `time.ts` with `fallback`
  option (`null|""|raw`); `optStr/optNum` single module with `coerce` option; 6 fetch-mock fixtures
  converge to one factory supporting both global `fetch` and injected `fetch:`.

### 3.6 QA / governance / mirrors

- `config/qa/status.json` generated by `scripts/production-inventory.mjs` → generated `docs/STATUS.md`
  (only current-status doc); older docs get historical banners.
- One blocking invocation per gate; `gate_self_test.ps1` wired into CI; waiver registry with expiry
  for unresolved registration sites; reachability triage: 13 reachable pass, 57 library-only
  non-blocking with evidence, 12 unconsumed + 12 unresolved blocking until wired or DELETE GATE.
- Mirror triage M1–M5: delete only if tests exist in wired targets; unique tests regenerated into
  `[[test]]` targets; stale-source unique tests ported or retired with coverage pointer; endpoint
  drift allowlists updated in the same PR as any M5 deletion.
- PA-10 lean defaults blocked until S0 cfg-gating is merged.

---

## 4. Roadmap (safe order)

| Wave | Scope | Canonical work | Deletions |
|---|---|---|---|
| W0 | Governance | DELETE GATE scripts, status.json/STATUS.md, negative controls, CI one-gate cleanup | none |
| W1 | Characterization + additive shims | Re-export facades, `ErrorProfile`, `DiscoveryPolicy`, `SchedulerFeature`, `StorePolicyHooks`, `api-client` options, tests | none |
| W2 | Low-risk cutovers | Config resolvers/defaults parity, parity_helpers, auth helpers, SSE contracts, frontend wrappers, dead plugin router | deprecate only |
| W3 | Scheduler + work execution | Kernel dispatch, card store, claim service, recovery/effect/health policies | after gates only |
| W4 | Storage | Dual-read/write migrations, owner queries, audit cursor, cursors, BackupManifest | after attestation only |
| W5 | Providers / ACP / AgentCard | Adapter consolidation, shared usage/OAuth helpers, dual-emission cards | after release |
| W6 | Prune | Staged S5 removals, orphan crates, mirrors, extractor | full DELETE GATE per candidate |

**Stop condition for every wave:** `cargo check --workspace --all-targets -j 1`, frontend
`tsc` + tests, drift/reachability/parity gates, `phoenix doctor` 0 Fail, route smoke, soak where
applicable. Any red gate reverts that wave's commit.

---

## 5. Global equivalence suite (master list)

- Scheduler: 40+ tests listed in §3.1 (parsers DST/steps/leap/seconds/L/AND; catch-up; batches;
  re-arm; run_now; backoffs B1–B6; terminal E1–E5; plugin IDs/health/no-global-ticker).
- Work: 15 tests listed in §3.2 (restart/owner/WIP/dependency/events/lease/cancel/guardian/
  settlement/auto-review/dead-letter/cooldown/effect/health).
- Storage: two-owner isolation, cursor monotonicity, checksum, backup attestation, recall ranking.
- API/config: route registry, all error bodies/statuses, validation parity (Rust/CI/Python),
  defaults value parity, discovery precedence, toolchain agreement.
- Frontend: timeout sentences, tri-state, formatter fallbacks, SSE reconnect backoff, both mock styles.
- Protocol: ACP method-by-method, AgentCard golden JSON ×3, A2A Python tests.
- Governance: negative controls for every gate, mirror non-loss, plugin-format ledger, status doc consistency.

---

## 6. Risk register / sign-off decisions

1. Catch-up ON vs OFF both preserved (recommended: do not unify).
2. `run_now` wording bug (says "due now" but re-arms to future) pinned, not fixed during consolidation.
3. Unused error variants retained for API compatibility.
4. Dependency gate sets and WIP rules are per-caller hooks; a single global choice would lose behavior.
5. `card-{seq}` IDs retained for reads one release after cutover.
6. Estop strictly higher priority than fleet kill switch (today they can disagree).
7. Governance effect status vocabulary mapped, not overwritten.
8. `{"detail"}` vs `{"error"}` wire shapes never merged without dual-emission.
9. Header-bearing SSE loops are an intentional exception to EventSource.
10. Lean defaults cannot be flipped until S0 cfg-gating lands.

---

## 7. Progress tracker

- [x] 8 duplication analysis agents — complete (~85 findings)
- [x] 6 design agents — complete (scheduler, work, governance, config/API/frontend, providers, storage)
- [x] Master plan written (this file)
- [x] W0 governance scripts + status layer (`e8b0a5f`, `133dd5e`)
- [x] W1 additive shims + characterization tests (`fe997ca`, `99f8a15`, `356855a`, `dc86780`, `fcd9cb0`)
- [x] W2 low-risk cutovers (`8884078`, `b211075`, `079fec7`, `f09033f`, `f21139a`)
- [x] W3 scheduler + work execution (`35d15f3`, `898fd29`, `83719f1`, `82ee8dd`, `051be30`)
- [x] W4 storage/provider/audit/docs (`fa9b74d`, `94076b2`, `4464d57`, `3d6b357`)
- [x] Wave 1 implementation started (model-config TOML authority; additive example/CI/doc
  work only). New paths: `config/models.toml`, `config/providers.toml`,
  `config/operator/models.example.toml`,
  `config/schema/{models,providers,operator}.schema.json`,
  `config/generated/{model-catalog,model-pricing,catalog-manifest}.json`,
  `scripts/check-model-config.mjs`, `scripts/generate-model-config.mjs`,
  `crates/contracts/phoenix-model-config/`, `crates/kernel/phoenix-config/src/model_config/`.
  Legacy inline tables remain in the examples; live gitignored config is untouched.
- [ ] W5 providers/ACP/cards — staged parity complete; full deletion after 2-release canary
- [ ] W6 staged deletions — plan-only (`config/qa/mirror-triage.json`); DELETE GATE required per candidate
- [ ] Binary rebuild/install/live smoke — pending final Rust check
- [ ] 30–90 day unattended soak — not possible in this session

---

## 8. Appendix A — Provider / ACP / A2A detailed design

### 8.1 Architecture finding (drives canonical choice)
`phoenix-ai-providers/Cargo.toml:8` explicitly says it is a standalone workspace root, reached only
through `phoenix-agent-ai` for catalog data/tests. The **live path** is `phoenix-model-providers` →
`phoenix-models::ModelRouter` (`phoenix-cli/server/{acp.rs:57,serve.rs:192,app_server.rs:120}`,
`host-composition/lib.rs:438,1426`, `phoenix-api/lib.rs:48,959`, ~220 call sites). Both stacks already
share wire decoding in `phoenix-provider-formats`. Duplication is in runtime traits/event shapes/usage
semantics, not HTTP decoders.

### 8.2 Canonical target
`phoenix-provider-contracts` + `phoenix-model-providers` + `phoenix-models`. The B trait
(`provider-contracts/base.rs:453-667`) is a superset (~30 methods) vs A's 3-method trait
(`ai-providers/registry.rs:7-23`); adapt A upward.

### 8.3 Capability port map (no feature deletion)
| Canonical home | Ported unique feature | Old source |
|---|---|---|
| `provider-contracts/src/events.rs` (new) | 13-kind `AssistantMessageEvent` stream, Writer, partial/diagnostics | `ai-types/event_stream.rs:11-256` |
| `provider-contracts/src/usage_marker.rs` (new) | `usage_reported`, `zero/reported/was_reported` | `agent-types/ai/mod.rs:429-490` |
| `provider-contracts/src/cost.rs` (new) | JsNumber cost math, Anthropic 5m/1h blend, BYOK scaling | `ai-types/{models.rs:11-44,cache_pricing.rs:5-69}`, `convert.rs:433-479` |
| `model-providers/src/providers/{codex_responses,bedrock_converse,google_vertex,mistral_conversations,responses,faux}/` | Codex WebSocket/SSE fallback, SigV4/h2c/credential process, GCP ADC, Mistral effort, reasoning summary, Azure deployment map, scripted faux | A provider modules |
| `model-providers/src/oauth/` | 4 login/refresh flows, PKCE, callback factory, token extractor | `ai-oauth/src/oauth/*` |
| `provider-formats/*` | fold A's `usage_has_token_fields`/`parse_chunk_usage` rules into 6 shared decoders | `convert.rs:396-479`, `stream.rs:34-41` |
| `models/model_catalog` | keep `models_generated.rs` data-only; re-export from A shim | `ai-types/models_generated.rs` |
| `ai-utils → provider-utils` | HTTP/SSE/TLS/JSON-repair/overflow/stream-failure helpers | `ai-utils/utils_inner/*` |

Unified `Provider::stream_events()` bridge lifts `MessageStream` to coarse events; A facade delegates
to canonical and converts back losslessly. Usage convergence: absent → `usage_reported=false` +
`None`/`zero()`; explicit zero → reported; `total=0` with nonzero parts → component sum;
cache-exclusive via `from_cache_exclusive_input`.

### 8.4 Two transports onto one ACP core
Create `AcpCore` with union method table = 19 ACP methods + `session/set_model` + `ping` + outbound
`session/update`/`session/request_permission`/`elicitation/create`. Each transport supplies a
`WireProfile`: stdio (`phoenix-acp/transport.rs:11-82`, `server.rs:195-316`) vs HTTP plugin
(`phoenix-a2a/router.rs:13-76`). Keep per-profile differences: error codes (`-32003` vs `-32000`),
advertised method sets, `session/set_mode` no-op (ACP `server.rs:276-278`) vs mutating (A2A
`lib.rs:451-470`), terminal/elicitation currently `INVALID_PARAMS` (`server.rs:302-313`) — golden-tested
before any completion. `AgentCardView::{AcpInitialize,A2aCard,A2aWrapped,A2aCapabilities,AlphaPeerCard}`
reproduce all four JSON shapes byte-for-byte (`u32` vs `"1.0"` string).

### 8.5 Cutover P0–P6
P0 characterization/golden JSON for provider fixtures + 28 methods + 4 cards → P1 canonical types
behind features → P2 A2A HTTP onto core (`legacy_a2a_dispatch` default legacy) → P3 provider adaptation
(`legacy-ai-providers` feature keeps old code) → P4 ACP stdio onto core (`legacy_acp_dispatch`) →
P5 OAuth convergence (`legacy-oauth-callbacks`) → P6 deprecate ≥2 releases then delete after G1–G6.

### 8.6 Gates G1–G6
G1 provider equivalence (9 A + all B providers; explicit-zero/absent usage; auth/redirect/refresh;
BYOK/Anthropic cost; transport-specific). G2 ACP method-by-method under both transports (error codes,
notifications, state transitions, permission/elicitation round-trips). G3 AgentCard snapshots. G4 OAuth
extractor/callback equivalence. G5 arch gates + `shared-vocabulary.toml` `boundary→same`,
`no_panics_baseline.toml` 42 entries, `g6-compat-shims.json`. G6 no production legacy imports, shims
warn ≥2 releases, tag before deletion.

### 8.7 Never delete
`phoenix-provider-contracts`, `phoenix-provider-formats`, `phoenix-models` router/adapters, plugin
manifests, and the four route/health surfaces. Plugin IDs preserved: `phoenix.models.providers.core`
(new canonical) and `phoenix.collaboration.core` (A2A HTTP, alias `phoenix.protocols.acp`).

---

## 9. Appendix B — Storage detailed design

### 9.1 Force invariants
I1 every read/write owner-scoped; I2 sequence/cursor allocation in the same transaction; I3 replay
outcomes typed and explicit (current violation `core.rs:4850-4852` silent `Ok(())` skip); I4 migration
files append-only with fail-closed checksum; I5 repositories stay `Arc<dyn Trait>` behind the facade;
I6 backup attestation; I7 no cross-tenant `owner_id` mutation or row drop without verified count.

### 9.2 Canonical families and migrations
- **Projects:** `phoenix_project*` is canonical (actually in use via `project_repository.rs:31,109,190,393`);
  legacy `project*` family (`0004:1206-1409`) is dead DDL plus dead `ProjectRecord` mirrors
  (`core.rs:400-509`, re-exported `facade/lib.rs:55-63`). Migration `0026_project_unification` copies
  typed rows into JSON payload, injects `phase='discovery'`/`state='active'`, converts `Datetime`→RFC3339,
  maps legacy owner label via `resolve_owner_values()`, ports the state index, and app-copies cascade.
  `0031_project_permissions` adds the **missing** owner-scoped grants (`0099:8-13` only covers legacy
  tables) — this is the cross-tenant exposure fix and must land first.
- **Audit:** canonical = `SurrealAuditRepository::append` (`audit_repository.rs:102-236`): owner-scoped
  replay, per-owner `audit_source_cursor`, typed duplicate outcome, event-id guard. Legacy
  `core.rs:4822-4886` becomes a compat adapter that builds an `AuditEvent`; preserve `detail`
  (canonical currently hardcodes `None` at `audit_repository.rs:207`) and caller timestamp. Keep the
  global `audit_cursor:global` row for monotonic seq (`tests/.../surreal_audit.rs:57-74`).
- **Message/group:** `*_for_owner` variants primary; unscoped methods moved to
  `GroupGraphAdminRepository` behind capability `storage.admin.unscoped`; group trait defaults
  (`contracts/group_graph_repository.rs:18-30`) changed from forward-and-filter to required.
- **Recall:** canonical `contracts/memory_substrate.rs:511,583`; port `RecallOrder`/`compare_by`
  (`strategies.rs:50,142-158`), `candidate_pool`/`all_scopes` (`memory.rs:450`), pin default limit 20
  (10 only for plugin strategy), map `associations`↔`graph_context`; HTTP DTO stays `boundary`.
- **Owner:** single tiny kernel owner crate shared by engine and `phoenix-config`; keep DDL tokens
  (`__PHOENIX_OWNER__`, `__PHOENIX_LEGACY_OWNER__`) and re-exports; arch gate `gates.rs:1935` rejects literals.
- **Conflict:** one union classifier in `phoenix-surreal-engine::conflict` with typed overloads;
  **drop `"already exists"`** from the superagent classifier (`durable_store.rs:96-99`) — retrying a
  duplicate creation replays a write. Preserve per-call-site attempt budgets.
- **Checkpoints:** three distinct concepts stay — rename to `GitCheckpointStore` (artifacts) and
  `WorkflowCheckpointStore` (persistence); unify the row DTO as tagged `CheckpointRow {key,owner_id,
  sequence,payload,at,kind}`; engine `engine_checkpoint` barrier remains distinct.
- **Proactive cursors:** `proactive_owner_cursor` canonical; `0028` backfills from global per owner;
  global writes frozen after dual-read release, table dropped in `0030`.
- **Manifest:** `backup/mod.rs:63-84` only; map `backup_id` (new optional field), `checksum_sha256`→
  `checksum`; delete `persistence/backup.rs` after gate.

### 9.3 Migration harness (all of 0026–0030)
Pre-attestation table `migration_attestation {version,table,owner,rows_before,checksum_before}` →
precondition assert (abort on mismatch, no `Ok(())`) → bounded per-owner batch backfill → post-attestation
with `Attestation::{Verified,Unattested,Counted}` → record version only after all groups succeed.
Flags: `PHOENIX_CONSOLIDATION_WRITE_LEGACY`, `..._READ_LEGACY`, `..._ALLOW_UNSCOPED=0`.
Dual-write canonical-first with explicit failure metric; dual-read canonical-first with `legacy_hit`
metric; remove fallback only after phase 4.

### 9.4 Cutover 0–6
0 instrument → 1 attest+dual-write (`0026`–`0029`, boot verify green) → 2 backfill verify (zero
collisions) → 3 dual-read diff (≥1 release zero diffs) → 4 flip reads to `*_for_owner` → 5 stop legacy
writes (tables frozen) → 6 destructive `0030` drop behind separate opt-in after backup rehearsal returns
`RowCountAttestation::Verified`.

### 9.5 Gates / tests
Two-owner isolation for project/group/audit (already present at `group_isolation_integration.rs:17-20`,
`audit_repository.rs:387-411`); cursor monotonicity (`surreal_audit.rs:57-74`); project event sequence;
proactive cursor isolation; DDL checksum tamper at boot (`connection/mod.rs:564-570`); backup validate
(`backup/mod.rs:473,575-576`); recall ranking golden (`strategies.rs:142-158`); remote permissions
projection (`0099:8-13` ported). Deletion only when: verified canonical counterpart for every legacy row,
zero code references, arch baselines regenerated, restore rehearsal Verified, two releases zero dual-read diffs.

### 9.6 Plugin format
Trait objects (`facade/src/runtime.rs:44-99`) unchanged; plugins never name a table. New consolidation
services registered as plugins (`phoenix.storage.project-unification`, `phoenix.storage.audit-unification`,
`phoenix.storage.cursor-unification`) with capability `storage.migrate` and manifest flags. Unscoped
access is a capability, not a default. Owner resolver injected; migration opt-in explicit (like `REBASELINE_ENV`).
