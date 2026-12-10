# Phoenix — Full Codebase Duplication & Redundancy Audit

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **Status:** READ-ONLY AUDIT — no source files were modified, deleted, or created by the audit.
> **Date:** 2026-11-28
> **Scope:** Entire repository (3,776 files excluding `.git`, `node_modules`, `target`, `.pnpm-store`, `.npm-cache`).
> **Method:** whole-repo SHA-256 file hashing, normalized-text hashing, 6-gram shingle near-duplicate detection, dependency-edge and import-graph tracing, plus 7 parallel domain deep-dive agents.
> **Companion documents:** `docs/STATUS.md` (generated current status), `docs/DUPLICATE_FEATURES_REPORT.md`, `docs/DUPLICATION_REMAINING_REPORT.md`.

---

## 0. Audit methodology and coverage

### 0.1 What was examined

| Area | Coverage |
|---|---|
| Source files by extension | 2,612 `.rs`, 186 `.ts`, 149 `.tsx`, 244 `.mjs`, 67 `.json`, 197 `.toml`, 37 `.surql`, 97 `.md`, 33 `.ps1`, 8 `.sh`, 10 `.js`, 4 `.css`, 7 `.yaml`, 4 `.yml` |
| Cargo workspace | 168 member manifests + root `Cargo.toml` + `default-members` + `workspace.dependencies` |
| API host crates | 19 `phoenix-api*` crates — 1,540 route registrations scanned |
| Frontend | `frontend/src` (335 `.ts`/`.tsx`), `frontend/scripts`, `frontend/tests`, `frontend/src-tauri` |
| Config/CI/scripts | root dotfiles, `config/**`, `scripts/**`, `.github/workflows/**`, `deploy/**`, `seed/scripts/**`, `apps/scripts/**` |
| Tests | `tests/cfg` (93 files), `tests/crates` (114), `tests/integration` (102), `tests/test-named-files` (43), `tests/fixtures` (11), `tests/qa-gates` (2) |
| Assets | `assets/**` — no duplicate hashes found |

### 0.2 Detection techniques

1. **Exact file hash** — SHA-256 over every candidate file; 10 duplicate groups found.
2. **Normalized exact hash** — strip comments/strings/whitespace, then hash; found additional identical modules with cosmetic differences.
3. **Near-duplicate detection** — tokenize normalized text into 6-grams, inverted index, containment `shared / min(len(a), len(b)) ≥ 0.55`; 70+ pairs found.
4. **Import/dependency tracing** — every `[dependencies]` edge in every `Cargo.toml`, every `pub use` facade, every `mod` declaration, and all `use foo::bar` statements to distinguish live from dead copies.
5. **Route collision scan** — `(method, path)` keys across all API crates.
6. **Domain deep-dives** — seven specialized read-only agents covering API parity, AI providers, scheduler, frontend, config/scripts, storage/work execution, and dead code/docs.

### 0.3 Limitations and explicit non-claims

- No `cargo build`, `cargo test`, `tsc`, or runtime smoke was executed. Findings marked "wiring verified" are static-analysis conclusions.
- Dynamic behavior through macros, `include_str!`, declarative manifests, or reflection was not executed.
- Generated artifacts (`config/generated/**`, vendor code, arch baselines) are excluded from "removable redundancy" unless they drift from their generator.
- Historical documents with explicit "NOT CURRENT STATUS" banners are excluded from doc-duplication findings.

### 0.4 Environmental observation

Three files present at audit start — `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`, `llm.example.yaml`, `llm.schema.json` — showed as deleted during the audit. The working tree was subsequently reset by external activity, restoring those files and removing this report's first copy. No tool used by this audit writes source files, and every subagent was explicitly instructed read-only. Later external activity also modified `Cargo.lock` and `docs/STATUS.md`. All of this is treated as pre-existing/concurrent conditions and is documented in findings **CF-03**, **DOC-06**, and **SCR-01**. Nothing in the source tree was restored or altered by this audit.

---

## 1. Executive summary

The repository is in a **post-consolidation, pre-deletion** state. Canonical implementations exist for nearly every duplication family, but their predecessors remain in the tree — often byte-identical, sometimes still live, frequently divergent. Two categories dominate:

1. **Consolidated-but-not-deleted duplication.** Kernel helpers, `ErrorProfile`, `api-client.ts`, `phoenix-model-providers`, and staged storage migrations were added in prior waves W0–W4, but the originals were never removed. This is the largest and safest win: ~2,000 lines of dead byte-identical code, ~530 lines of copied API helpers, and scores of facade shims that can become `pub use` in a single commit each.
2. **Live parallel implementations.** Two LLM provider stacks, two card stores, two execution cores, six cron parsers, nine tick loops, two audit append paths, two project table families, and four owner resolvers. These carry **behavior that must be preserved as named options** before any merge; they require characterization tests and staged cutover.

### Headline numbers

| Metric | Verified count |
|---|---|
| Byte-identical duplicate source files (whole-file SHA-256) | 10 groups |
| Near-duplicate file pairs (normalized containment ≥ 0.55) | 70+ |
| Dead byte-identical source lines in one crate (`phoenix-agent-terminal-ui`) | **1,772** |
| Cron/schedule parsers | **6 core + 2 auxiliary** |
| Tick/dispatch loops | **9** |
| Live duplicate card stores / execution cores | **2 / 2** |
| Raw `Utc::now().to_rfc3339()` calls vs canonical `now_rfc3339()` | **455 vs 39** |
| Unreferenced mirror test files | **93 in `tests/cfg` + 43 in `tests/test-named-files`** |
| Empty wired `.rs` files | **5** |
| Route registrations scanned / true same-method collisions | **1,540 / 0** |
| Duplicate `reqwest` major versions compiled | **2** (`0.12` + `0.13`) |
| Workspace members with zero Cargo dependents | **10** (5 missing from G8 baseline) |
| Frontend bespoke dialogs bypassing `Modal` | **11** |
| Frontend click-outside/Escape implementations | **13** |
| Frontend local async state machines | **10** |
| Model-config validator implementations | **2 live + 3 declarative schemas** (divergent rules) |

### Overall ratings

| Dimension | Rating |
|---|---|
| Exact code duplication | HIGH |
| Logical duplication | HIGH |
| Functional duplication | CRITICAL |
| Component/UI duplication | MEDIUM–HIGH |
| API/backend duplication | HIGH |
| Data/state duplication | HIGH |
| Architecture/structure | HIGH |
| Styling/design | LOW–MEDIUM |
| Dependency/config | HIGH |
| Testing duplication | MEDIUM |
| Dead code | MEDIUM–HIGH |

---

## 2. Critical duplication findings

### C-01 — Two complete LLM provider stacks

- **ID:** C-01 · **Category:** functional + architectural · **Severity:** CRITICAL
- **Files (A-stack):** `crates/plugins/agents/phoenix-ai-providers/src/**` (53 `.rs`), `phoenix-agent-ai/src/**`, `phoenix-ai-types/src/**`, `phoenix-ai-utils/src/**`, `phoenix-ai-oauth/src/**`
- **Files (B-stack):** `crates/plugins/models/phoenix-model-providers/src/**` (28 `.rs`), `phoenix-models/src/**`, `crates/contracts/phoenix-provider-contracts/src/**`, `phoenix-provider-formats/src/**`
- **Names:** 3-method legacy `Provider` trait (`ai-providers/registry.rs:7-23`) vs 26-method canonical `Provider` (`provider-contracts/src/base.rs:465-677`); `AssistantMessageEvent` declared 3×; 4 distinct `Usage` types.
- **What is duplicated:** OpenAI, Anthropic, Google, Codex, Bedrock, Mistral providers implemented in both stacks; event-stream types; cost math; OAuth flows; catalog discovery.
- **Relationship:** Same domain, two type systems. **Verified negative:** pairwise unique-code overlap between any A-stack and B-stack provider file is **<20%** — this is architectural duplication, not copy-paste.
- **Wiring evidence:** `phoenix-agent-ai/Cargo.toml:17` depends on `phoenix-ai-providers`; `phoenix-model-providers/Cargo.toml:25` depends on `phoenix-agent-ai` but has **zero** `phoenix_agent_ai::` source references. Live code reaches A-stack only through three helpers: `phoenix-models/src/model_catalog/fetch.rs:70` (TLS builder), `pinning.rs:106` (`zero_model_cost`), `transports.rs:238-240` (`models_generated` getters). No `phoenix_agent_ai::stream`, `::registry`, or `::providers` use outside `phoenix-agent-ai` itself; no `phoenix_ai_providers::stream` use anywhere.
- **Canonical:** `phoenix-model-providers` + `phoenix-provider-contracts` + `phoenix-provider-formats` + `phoenix-models`.
- **Preserve:** A-stack-only transports (Codex websocket fallback, Bedrock eventstream/h2, Azure/OSS responses hooks), `canonical_bridge.rs:20-461` dual-emission, explicit-zero usage marker semantics, all 19 ACP methods.
- **Impact:** removes one complete provider runtime from the build graph, one trait universe, one event type family.
- **Complexity:** very high · **Regression risk:** very high
- **Approach:** P0 characterization (golden JSON, 28 methods, 4 cards) → P1 canonical types behind features → P2 A2A HTTP onto core → P3 provider adaptation (`legacy-ai-providers`) → P4 ACP stdio onto core → P5 OAuth convergence → P6 deprecate ≥2 releases → delete after gates G1–G6.

### C-02 — Two card stores, two execution cores, four claim sites

- **ID:** C-02 · **Category:** functional · **Severity:** CRITICAL
- **Files:** `phoenix-kanban/src/services/kanban_service.rs:269-660`; `phoenix-company-workspace/src/lib.rs:542-1690`; `phoenix-kanban/src/kanban.rs:500-892`; `phoenix-orchestrator/src/lib.rs:860-1450`; `phoenix-orchestrator/src/execution_hooks.rs:1-324`; `phoenix-orchestrator/src/claim_service.rs:1-174` (inert skeleton); `phoenix-ticket-worker/src/ticket_worker/worker_loop.rs:91-315`
- **What is duplicated:** `KanbanService::create_card_scoped/move_card/update_card/sync_cards/start_work/stop_work` vs `Workspace::create_card/move_card/update_card` both write the `task` table; `execute_claimed_task` (1030-1119, legacy) vs `execute_verified_claim_inner` (1299-1450, canonical) duplicate parse/lease/cancel/heartbeat/shutdown; four claim implementations (orchestrator `claim`, `ClaimService` skeleton, ticket worker `claim_next`, `TaskRepository::claim_next_task`).
- **Relationship:** Same lifecycle, different policy sets — already characterized by inert `StorePolicyHooks` (`policy_hooks.rs:1-195`) and `ExecutionHooks` (`execution_hooks.rs:1-324`).
- **Canonical:** `KanbanService` as single write path; `execute_verified_claim_inner` parameterized by `ExecutionHooks`; implement `ClaimService` over `TaskRepository::claim_next_task`.
- **Preserve:** WIP on create/move with Done exemption and self-exclusion; dependency gate `Review|Testing|Approval|Done` vs all statuses; unknown-bot validation; `card-{seq}` vs `card-{uuid}` IDs; dotted vs snake_case event kinds; bounded 5s cancel vs unbounded lease-loss await; guardian/park; swarm settlement; auto-review opt-in/900s/2 attempts; per-caller attempt budgets.
- **Impact:** one coherent task lifecycle, no divergent state-machine behavior · **Complexity:** high · **Regression risk:** very high
- **Approach:** shadow counters → adapters → single card store → single execution core → claim service → policy consolidation → prune after 30-day zero traffic.

### C-03 — API kernel helpers copied into live parity/host crates

- **ID:** C-03 · **Category:** exact · **Severity:** HIGH
- **Files:** `phoenix-api-kernel/src/lib.rs:1000-1331,1479-1685,868-879` ↔ `phoenix-api-parity-completion/src/lib.rs:31-201`, `phoenix-api-shared-helpers/src/lib.rs:51-62`, `phoenix-api/src/lib.rs:4341-4692,5149-5153`
- **Names:** `record_json`, `record_with_events_json`, `load`, `require_state`, `mutate_with_state`, `mutate`, `transition`, `journal`, `required_str`; `generate_goal_plan` (95 lines), `apply_goal_plan` (234 lines byte-identical), `goal_json`, `task_json`; `resolve_owner`.
- **Evidence:** `parity-completion/src/lib.rs:52-59` states helpers are "copied verbatim below until they are promoted to the kernel" — kernel already has them. Kernel doc at `:9-12` says goal-plan code "lived in `phoenix-api/src/lib.rs` verbatim until the W0 kernel wave". All crates live: parity-completion is a workspace member (`Cargo.toml:40`), a `phoenix-api` dependency (`phoenix-api/Cargo.toml:12`), and merged via `routes/parity/mod.rs:46`.
- **Canonical:** `phoenix_api_kernel::parity_helpers`; make kernel `apply_goal_plan` public.
- **Impact:** ~530 lines removed, one source of truth for ledger/state/error envelopes · **Complexity:** low · **Regression risk:** low

### C-04 — Six cron parsers and nine tick loops

- **ID:** C-04 · **Category:** logical + functional · **Severity:** HIGH
- **Parsers:** `scheduler-cron/src/cron/mod.rs:139-437` (IANA/TZ, 5-field, DST); `phoenix-scheduler/src/schedule.rs:54-345` (UTC + natural language); `phoenix-scheduler/src/automations/cron.rs:77-514` (6-field seconds/`L`/`+`/inverse); `automations/schedule.rs:24-175`; `kernel/schedule.rs:13-88` (duplicate tagged trigger shape); `phoenix-superagent/src/engine/cron_source.rs:51-255` (numeric-only, 8-year horizon, durable cursor); auxiliary: `phoenix-swarm/.../cron_job.rs:8-34` (duration parser duplicating `schedule.rs:139-158`); `agent-terminal-ui/.../heartbeats_picker/schedule.rs:1-90` (display tokenizer with `@hourly` macros).
- **Loops:** `orchestrator/src/scheduler.rs:75-283` (catch-up OFF 3600s, batch 100/32, re-arm-before-execute); `orchestrator/src/control_plane.rs:347-412`; `automations/service.rs:418-692` (receipt at-most-once, batch 32, 10-failure disable); `scheduler/src/lib.rs:245-336` + `phoenix-cli/src/server/serve.rs:1867-2028` (catch-up ON 120s, batch 2, phase-preserving re-arm); `serve.rs:1733-1863` (three `interval→Skip→select!` wrappers); `goal-engine/mod.rs:303-365`; `swarm/cron_job.rs:93-134`; `superagent/cron_source.rs:192-255`; management surfaces `cron_tool.rs`, `api-integrations/cron.rs`, `api-parity-rest/scheduled.rs`.
- **Policy differences to preserve:** catch-up ON/OFF; `MissedTickBehavior::Delay` vs `Skip`; grammar scope; claim batches 2/32/100; backoff caps 8s/30s/3600s; terminal thresholds 10/5/3 + reversible-effect unwind; QA-122 "due now" wording bug (explicitly pinned); plugin ID alias `phoenix.automation.core`.
- **Canonical:** `phoenix-scheduler` kernel + `SchedulerFeature` trait carrying all hooks, with one canonical plugin ID and a legacy alias.
- **Impact:** one scheduler, ~10 loops collapsed · **Complexity:** very high · **Regression risk:** very high

### C-05 — Two audit append paths, two project table families, four owner resolvers

- **ID:** C-05 · **Category:** functional + data · **Severity:** HIGH
- **Files:** `phoenix-storage-core-repos/src/repositories/core.rs:4822-4886`; `phoenix-storage-misc-repos/src/repositories/audit_repository.rs:99-242`; `config/migrations/0004_core.surql:1206-1410` vs `0015_project_domain.surql:4-84` + `0026_project_unification.surql:31-59` + `0029_canonical_dto_fields.surql:9-10`; `phoenix-storage-work-repos/src/repositories/project_repository.rs:115-437`; `phoenix-storage-company-repos/src/company_project_recall.rs:66-148`; `phoenix-surreal-engine/src/connection/mod.rs:126-209`; `phoenix-storage-schema/src/migrations.rs:83-93,160-201`; `contracts.rs:14`; `config/owner.json:2-3`; `phoenix-projects/src/api/handlers.rs:47-248`; `subagents/src/config.rs:17-55`; `war_room_repository.rs:9`
- **What is duplicated:** legacy `append_audit` hardcodes `kind='agent_run'`, `actor='system'`, `source_sequence=1`, uses global `audit_cursor:global`, unscoped replay, `UPSERT … RETURN NONE`; canonical `append_with_detail` is owner-scoped with per-owner `{owner}::{source}` cursor, typed duplicate outcome, `CREATE`. Two project families (15 tables each: legacy typed columns vs canonical flattened JSON payload). Owner literals: `configured_owner()` vs compile-time `"local-user"`, `"default"`, `"local"`.
- **Relationship:** Same domain, different isolation guarantees — a customized owner scope produces mixed values in one process.
- **Canonical:** `AuditReadRepository::append_with_detail`, `phoenix_project_*` tables, `configured_owner()`.
- **Preserve:** legacy `detail` passthrough and `agent_run` classification; canonical cross-owner conflict error; `u64::MAX`/zero-sequence sentinel allocation in the same transaction; numeric `seq` return; migration 0027 cursor backfill must not rewind; 0026 owner-scoped grants; no destructive 0030 until phase 6.
- **Impact:** cross-tenant isolation correctness · **Complexity:** high · **Regression risk:** very high
- **Approach:** instrument → attest+dual-write (0026–0029) → backfill verify → dual-read diff (≥1 release zero diffs) → flip reads → stop legacy writes → optional destructive drop after backup rehearsal.

### C-06 — Diverging model-config validators and stale authority references

- **ID:** C-06 · **Category:** configuration · **Severity:** HIGH
- **Files:** `scripts/check-model-config.mjs:26-534` (I1–I10) vs `crates/contracts/phoenix-model-config/src/validate.rs:43-649`; `config/schema/providers.schema.json:49`; `config/models.toml`, `config/providers.toml`, `config/generated/{model-catalog,model-pricing,catalog-manifest}.json`
- **Divergences:** JS `ENV_NAME` `/^[A-Z0-9][A-Z0-9_]*$/` (`:39`) accepts `302AI_API_KEY`; Rust (`:43-51`) rejects it; schema `:49` agrees with JS. JS `:395-401` requires `provider == canonical_id` prefix; Rust `:528-537` requires declared provider FK. Secret-prefix lists and pricing-rule detectors differ (JS `:280-282,463` vs Rust `:75-93,116-141`). JS alone checks physical line hashes, duplicate `default_model`, ledger; Rust alone checks FK provider caps and dotted paths.
- **Case-collision defect:** `config/generated/model-pricing.json:28388/28436` (`moark/DeepSeek-V4-Flash` vs `moark/deepseek-v4-flash`) and `:30872/30884` (`nano-gpt/moonshotai/Kimi-K2-Instruct` vs lowercase). 8,874 keys, 8,872 case-insensitively unique; `check-model-config.mjs:183-189` uses exact `Set` keys and cannot detect it.
- **Canonical:** TOML authorities + generated hash-gated JSON; Rust rule library as source, JS gate as CI wrapper.
- **Preserve:** JS-only physical-line/hash/ledger checks; Rust-only parsed-object diagnostics; `PHOENIX_MODEL_CONFIG_V2=off` escape hatch.
- **Impact:** CI/runtime config disagreement · **Complexity:** medium · **Regression risk:** medium

### C-07 — 1,772 lines of dead byte-identical source in `phoenix-agent-terminal-ui`

- **ID:** C-07 · **Category:** dead + exact · **Severity:** HIGH
- **Files:** `phoenix-agent-terminal-ui/src/daemon_client.rs` (666 lines, SHA `9F60D06C…`), `direct_transport.rs` (572, `D78B28BE…`), `keybindings.rs` (534, `E67CF0B8…`)
- **Evidence:** `lib.rs:41,43,66` re-exports `phoenix_tui_daemon_client::{daemon_client,direct_transport}` and `phoenix_tui_keybindings::keybindings`; there are no `mod` or `#[path]` declarations for the local files. All 141 `crate::daemon_client`/`crate::direct_transport`/`crate::keybindings` references resolve to the re-exports. Files are tracked but not compiled.
- **Canonical:** the extracted crates · **Action:** delete local copies only
- **Impact:** −1,772 lines, zero behavior change · **Complexity:** trivial · **Regression risk:** very low

---

## 3. Complete findings summary table

| ID | Category | Files involved (key) | Severity | Est. impact | Recommended action |
|---|---|---|---|---|---|
| C-01 | Functional/architectural | ai-providers vs model-providers (81 files) | CRITICAL | One provider runtime removed | Facade → B-stack, staged delete |
| C-02 | Functional | kanban, company-workspace, orchestrator, ticket-worker | CRITICAL | Unified task lifecycle | One store/core + policy hooks |
| C-03 | Exact | api-kernel ↔ parity-completion ↔ shared-helpers ↔ api | HIGH | −530 LOC | Replace with `pub use` |
| C-04 | Logical/functional | 6 parsers, 9 loops | HIGH | One scheduler | Kernel + `SchedulerFeature` |
| C-05 | Functional/data | core.rs, audit_repository.rs, migrations, owner constants | HIGH | Cross-tenant safety | Staged dual-read cutover |
| C-06 | Config | check-model-config.mjs vs validate.rs | HIGH | CI/runtime parity | One rule source |
| C-07 | Dead/exact | 3 terminal-ui source files | HIGH | −1,772 LOC | Delete unreferenced copies |
| EX-01 | Exact | superagent `ids.rs` ×2 (89) | MED | −89 LOC | Re-export from child crate |
| EX-02 | Exact/styling | `color.rs` ×2 (451) + `color_support.rs` | MED | −451 LOC | One color module |
| EX-03 | Exact | `profile.toml` ×2 | LOW | −1 file | Delete unreferenced copy |
| EX-04 | Exact | peer_discovery_support ↔ peer_discovery (~125) | HIGH | One validator set | Share support module |
| EX-05 | Exact/crypto | parity_compat ↔ channels_ext secret encrypt/decrypt | HIGH | Crypto single-source | Move to kernel |
| EX-06 | Exact | agent-memory ↔ parity_compat service factories | MED | −50 LOC | Shared factory |
| EX-07 | Exact | ai-providers/registry ↔ ai-types/registry (72) | HIGH | One trait | Keep ai-providers, shim |
| EX-08 | Exact | ai-providers/stream ↔ agent-ai/stream (360) | HIGH | −360 LOC | Facade delegates |
| EX-09 | Exact | event_stream.rs ↔ provider-contracts/events.rs (73.8%) | HIGH | One event type | Use canonical + bridge |
| EX-10 | Exact | cache_pricing.rs ↔ cost.rs; convert.rs `reported_cost` | HIGH | One cost math | Use provider-contracts::cost |
| EX-11 | Exact | oauth callback.rs ↔ anthropic_callback.rs (237) | MED | −237 LOC | Generic callback server |
| EX-12 | Exact | openai_codex.rs PKCE; `now_ms()` ×2 | MED | −30 LOC | Use `pkce.rs` |
| EX-13 | Near-exact | phoenix-mcp/tasks.rs ↔ phoenix-mcp-tasks (94%) | MED | −450 LOC | Consolidate |
| EX-14 | Exact | 2 test-named-files mirrors | MED | −2 files | Delete mirror copies |
| EX-15 | Exact (guarded) | Dockerfile ↔ Dockerfile.production | LOW | Keep | Drift test guards it |
| EX-16 | Exact | frontend `countText` ×6, formatters ×3 | MED | −80 LOC | `lib/format*.ts` |
| EX-17 | Exact | `TODO_STATUSES` ×2 | MED | One constant | Export from `sse-reducer.ts` |
| EX-18 | Exact | 6 plugin lifecycle impls | LOW | Macro/default impl | SDK default trait impls |
| LG-01 | Logical | `require_workflows_read` ×2 | MED | One auth check | Share helper |
| LG-02 | Logical | 5× Unavailable→501 mapping | MED | One error mapper | `unimplemented_error()` |
| LG-03 | Logical | 3 `unavailable()` wrappers (503 vs 501) | MED | Consistent wire | `unavailable_with(profile)` |
| LG-04 | Logical | `error_response`/`api_err` ×4 | MED | One 500 helper | `api_error_json` |
| LG-05 | Logical | 6 admin checks | MED | One policy | `require_admin()` |
| LG-06 | Logical | 3 `ledger_for` wrappers | LOW | −15 LOC | Direct call |
| LG-07 | Logical | 3 PhoenixError→HTTP mappers | MED | Managed seam | `map_error_with(profile)` |
| LG-08 | Logical | `detail`/`error` normalization ×4 | LOW | One helper | `error_text()` |
| LG-09 | Logical | SSE headers ×3; 2 omissions | MED | One SSE helper | `sse_response()` |
| LG-10 | Logical | `event_json` ×3 | LOW | One serializer | Shared envelope |
| LG-11 | Logical | `contract_json` ×2 | LOW | One projection | Shared serializer |
| LG-12 | Logical | 7 API crate-root shims | LOW | One prelude | `route_prelude` |
| LG-13 | Logical | `owner_of` ×4, `now_seconds` ×3 | LOW | Canonical helpers | Kernel helpers |
| LG-14 | Logical | 455 raw timestamps vs 39 helper calls | MED | Consistency | Adopt `now_rfc3339` |
| LG-15 | Logical | 39 remaining `api_error` literals | MED | Wire consistency | Use `ErrorProfile` |
| LG-16 | Logical | Usage lists + 4 `Usage` types | HIGH | One usage model | Canonical `Usage` |
| LG-17 | Logical | 5 endpoint/URL resolvers | MED | One resolver | `config/endpoints.json` |
| LG-18 | Logical | 4 bootstrap/readiness script pairs | MED | One helper/platform | Shared helper |
| LG-19 | Logical | 7 toolchain pin sites | MED | One source | Generate from versions.json |
| LG-20 | Logical | 3× duplicate CI gate invocations | MED | Clearer CI | One blocking invocation |
| LG-21 | Logical | 2× secret/PII sweep rules | MED | One rule set | `check-endpoint-drift.ps1` |
| LG-22 | Logical | frontend SSE decoder ×4 | HIGH | One codec | `sse-body.ts` |
| LG-23 | Logical | frontend envelope coercion ×10 | LOW | One module | `api-envelope.ts` |
| LG-24 | Logical | frontend timeout/error text ×3 | LOW | One policy | `timeout-policy.ts` |
| LG-25 | Logical | frontend backoff 30_000 ×3 | LOW | One constant | `timing-constants.ts` |
| LG-26 | Logical | frontend tool verdict ×2 | LOW | One vocabulary | `tool-verdict.ts` |
| LG-27 | Logical | frontend duration formatters ×5 | LOW | One formatter | `formatElapsed(ms)` |
| LG-28 | Logical | status/card vocab ×4 | MED | One conversion table | `TaskState` table |
| LG-29 | Logical | owner literals ×4 | HIGH | One resolver | `configured_owner()` |
| LG-30 | Logical | cursor high-water-mark ×6 | MED | One cursor helper | Owner-scoped generic |
| LG-31 | Logical | conflict classifiers ×2 | LOW | Consistent retries | `is_retryable_conflict()` |
| LG-32 | Logical | DDL 15-table list ×4 | MED | One generated list | Generate from migrations.rs |
| LG-33 | Logical | kill-switch reads ×4 | MED | One repository | `KillSwitchRepository` |
| FN-01 | Functional | quota-claims fetch ×2 | MED | One network read | `lib/quota-claims.ts` |
| FN-02 | Functional | multimodal request vs api-client | MED | One transport | `createApiClient` variant |
| FN-03 | Dead/functional | model-providers.ts, model-discovery.ts | MED | Unwired clients | Wire or remove |
| FN-04 | Functional | 4 automation management surfaces | MED | One action API | Service + adapters |
| FN-05 | Functional | 4 checkpoint concepts | LOW | One tagged DTO | `CheckpointRow{kind}` |
| FN-06 | Functional | 4 recovery machines | LOW | Vocabulary only | Shared enum (do not merge) |
| FN-07 | Functional | 2 `BackupManifest` types | LOW | Rename legacy | `PersistedBackupManifest` |
| UI-01 | Component | 11 bespoke dialogs vs `Modal` | MED | One dialog family | `Modal`/`Drawer`/`Popover` |
| UI-02 | Component | 13 click-outside/Escape | MED | One hook | `useDismissable` |
| UI-03 | Component | 10 async state machines | MED | One hook | `useAsyncRead` |
| UI-04 | Component | LionPet/ToolGroup/SubagentCard shims | LOW | Remove dead shims | Delete/consolidate |
| UI-05 | Data/UI | `WorkspaceView` union ×2 | MED | One type | Import from workspace-view.ts |
| AR-01 | Architectural | ~19 storage crates; 63-line export list ×2 | HIGH | 3–4 crates | Collapse + re-export module |
| AR-02 | Architectural | scheduler kernel inert types | MED | One type universe | Cut over or delete |
| AR-03 | Architectural | `ClaimService` skeleton | MED | Implement or delete | Implement canonical |
| AR-04 | Architectural | ai-providers false "standalone" comment | LOW | Doc truth | Fix comment |
| AR-05 | Architectural | stale `phoenix-api-parity` comment | LOW | Doc truth | Fix comment |
| AR-06 | Architectural | 10 zero-dependent members, 5 undeclared | MED | Gate accuracy | Regenerate G8 baseline |
| CF-01 | Dependency | reqwest `0.12` + `0.13` | MED | One HTTP client | Align versions/features |
| CF-02 | Dependency | 5 unused workspace deps | MED | Clean manifest | Keep with crates or remove together |
| CF-03 | Config | stale `llm.yaml` refs in 6 files | HIGH | Working setup | Bootstrap from TOML |
| TS-01 | Testing | 93 `tests/cfg` mirrors | MED | −93 files | Triage M1–M5 |
| TS-02 | Testing | 43 `test-named-files`, 2 exact copies | MED | Keep archive | Port tests before deleting |
| TS-03 | Testing | 5 empty `.rs` files | MED | Rehydrate tests | Restore from mirror |
| TS-04 | Testing | frontend 6+ fetch mocks | MED | One harness | `fetch-harness.mjs` |
| TS-05 | Testing | ~100 TS→data-URL loaders | MED | One helper | `test-modules.mjs` |
| TS-06 | Testing | 5 near-duplicate TUI integration tests | MED | One harness | Shared test helper |
| DOC-01 | Docs | `docs/STATUS.md` hash staleness | HIGH | Truthful status | Regenerate inventory |
| DOC-02…05 | Docs | 8 stale/contradictory docs | MED | No contradictions | Add historical banners |

---

## 4. Exact code duplication — full detail

### EX-01 — `ids.rs` duplicated between superagent crates
- **Files:** `crates/plugins/proactive/phoenix-superagent/src/ids.rs` ↔ `crates/plugins/proactive/phoenix-superagent-integrations/src/integrations/ids.rs`
- **Hash:** SHA `4EEAF2F27D16…`, 3,176 B, 89 lines, byte-identical.
- **Names:** `key(parts: &[&str]) -> String` — SHA-256 over parts joined by `\u{1f}`, hex of first 16 bytes.
- **Wiring:** both live — `phoenix-superagent/src/lib.rs:19 pub mod ids;` and `integrations/mod.rs:1 pub(crate) mod ids;`; parent depends on child (`phoenix-superagent/Cargo.toml:20`). Consumer examples: `cost_ledger.rs:5,328`, `policy.rs:134`, `replay.rs:240`, `engine/cron_source.rs:8`.
- **Canonical:** child module; make it `pub` and re-export from parent.
- **Impact:** −89 LOC · **Complexity:** trivial · **Risk:** low

### EX-02 — Color logic written three times
- **Files:** `phoenix-tui/src/style/color.rs` (451 lines) and `phoenix-tui-render/src/support/color.rs` (451 lines) byte-identical SHA `B6FFF278…`; `phoenix-tui/src/terminal_workspace/color_support.rs` 93% containment.
- **Wiring:** `phoenix-tui/src/style/mod.rs:1 pub mod color;` plus re-exports at `:8`; `phoenix-tui-render/src/support/mod.rs:1 pub mod color;`; `phoenix-tui/Cargo.toml:22` depends on `phoenix-tui-render`.
- **Consumers:** `style/palette.rs:157,243,256,262,267,287,295,358,377`; `phoenix-agent-terminal-ui/src/theme.rs:363` calls `phoenix_tui::style::color::indexed_to_rgb`.
- **Canonical:** `phoenix-tui-render::support::color`; replace local file with `pub use` and keep local inline tests at `color.rs:266`.
- **Preserve:** `color_support.rs` renders compact `0G`/`x.xG` glyphs vs `GiB` elsewhere.

### EX-03 — Duplicate example profile TOML
- **Files:** `crates/examples/plugins/composition/profile.toml` (349 B) ↔ `examples/plugins/composition/profile.toml`, identical SHA `D4277E07…`, normalized-hash identical.
- **Wiring:** only `examples/plugins/composition/profile.toml` is referenced (`crates/kernel/phoenix-plugins/examples/profile.rs:97`); the `crates/examples` copy has zero references.
- **Action:** delete `crates/examples/plugins/composition/profile.toml` — safe now.

### EX-04 — Peer discovery support helpers
- **Files:** `phoenix-api-parity-peer/src/peer/peer_discovery_support.rs:6-9,11-24,26-56,58-125` ↔ `phoenix-api-parity-peer-ext/src/peer_discovery.rs:712-779,781-794,796-826` and `peer_network.rs:405-411`
- **Names:** `valid_peer_id`, `bounded_string_list`, `bounded_skills`, `sanitize_card` (68-line function).
- **Evidence:** support file header `:1` says "Support helpers copied from peer_discovery"; file-level 6-gram overlap ~70%; only diff is `pub` vs `pub(crate)`.
- **Canonical:** parity-peer support module re-exported by `parity-peer-ext/src/lib.rs:8`; change to `pub` and import.

### EX-05 — Duplicated AES-GCM channel secret helpers (security-sensitive)
- **Files:** `phoenix-api-execution/src/parity_compat.rs:90-125,127-179` ↔ `phoenix-api-parity-rest/src/channels_ext.rs:108-143,145-197`
- **Names:** `encrypt_channel_secret`, `decrypt_channel_secret`
- **Evidence:** normalized bodies identical; same AAD string `phoenix-channel-credential:v1:{owner_id}:{provider}:{field}`, same AES-256-GCM envelope, same error sentences. Both live (`execution/operations.rs:280,361`; `channels_ext.rs:449,933`).
- **Impact:** a key-format change must be made twice · **Canonical:** `phoenix-api-kernel` · **Complexity:** low · **Risk:** medium (crypto golden-vector test required)

### EX-06 — Memory service factories
- **Files:** `phoenix-api-cognitive/src/cognitive/agent_memory.rs:830-852,854-864` ↔ `phoenix-api-execution/src/parity_compat.rs:15-37,39-49`
- **Names:** `consolidation_service`, `model_detector` (exact), `memory_plugin_service` (minor differences)
- **Evidence:** `parity_compat.rs:1-2` says helpers "used to be private helpers of other route families".
- **Canonical:** shared memory-service factory in `phoenix-api-shared-helpers` or kernel.

### EX-07 — Legacy provider trait/registry
- **Files:** `phoenix-ai-providers/src/registry.rs:1-136` ↔ `phoenix-ai-types/src/registry.rs:1-72`
- **Evidence:** 100% of the smaller file's unique code lines identical — `Provider` trait (3 methods `api`, `stream`, `stream_simple`), `RegisteredProvider`, `registry()`, `register_api_provider`, `get_api_provider`, `get_api_providers`, `unregister_api_providers`, `clear_api_providers`. ai-providers adds builtins + `ProviderRegistry` at `:74-136`.
- **Wiring:** `phoenix-ai-types` copy has zero importers.
- **Canonical:** `phoenix-ai-providers::registry`, keep builtin registration list.

### EX-08 — Stream implementation copy
- **Files:** `phoenix-ai-providers/src/stream.rs:1-360` ↔ `phoenix-agent-ai/src/stream.rs:1-389`
- **Names:** `resolve_provider`, `estimated_input_tokens`, `user_content_block_chars`, `clamp_output_budget`, `stream`, `complete`
- **Evidence:** 100% unique-code-line overlap; agent-ai adds doc header `:1-8`, `canonical_bridge` import `:12`, and `stream_canonical`/`complete_canonical` at `~370-389`. Asymmetry: `registry` is re-exported by `agent-ai/src/registry.rs:3` but `stream` was copied locally, so the ai-providers copy is dead.
- **Canonical:** facade in `phoenix-agent-ai` delegating to `phoenix_ai_providers::stream`.

### EX-09 — Event stream type family
- **Files:** `phoenix-ai-types/src/event_stream.rs:11-289` ↔ `phoenix-provider-contracts/src/events.rs:26-475`; third declaration at `phoenix-agent-types/src/ai/mod.rs:666`
- **Evidence:** 73.8% identical code lines (172/233). Types: `AssistantMessageEvent`, `AssistantMessageEventExt`, `SharedState`, `Shared`, `AssistantMessageEventWriter`, `AssistantMessageEventStream`, `create_assistant_message_event_stream`, `initial_assistant_message`, `empty_content`.
- **Bridge:** `phoenix-agent-ai/src/canonical_bridge.rs:20-461` (640 lines total).
- **Preserve:** canonical uses poison-tolerant `lock().unwrap_or_else(|e| e.into_inner())` (`events.rs:300,317,387,405,423`) vs legacy `.unwrap()`; canonical `ToolCall` carries `partial_json`; explicit-zero usage marker survives both directions (`canonical_bridge.rs:586-618`).

### EX-10 — Cost math
- **Files:** `phoenix-ai-types/src/cache_pricing.rs:3-69` ↔ `phoenix-provider-contracts/src/cost.rs:11-13,126-192`; `phoenix-ai-types/src/models.rs:11-44` ↔ `cost.rs:88-124`; `phoenix-ai-providers/src/providers/openai_completions/convert.rs:481-496` ↔ `cost.rs:199-214` (**byte-for-byte identical** `reported_cost`); `convert.rs:460-477` ↔ `cost.rs:219-253` (`scale_to_reported_cost`).
- **Evidence:** three constants identical (`0.1`, `1.25`, `2.0`); `AnthropicCacheCreationUsage`, `get_anthropic_cache_costs`, `get_anthropic_cache_write_cost` byte-equivalent; canonical helpers used only by their own tests (`cost.rs:383,397`).
- **Preserve:** BYOK upstream-cost rule, zero-estimate token apportioning, Anthropic 5m/1h blend, legacy `&Model`-based signature.

### EX-11 — OAuth callback servers
- **Files:** `phoenix-ai-oauth/src/oauth/callback.rs:11-112,114-248` ↔ `anthropic_callback.rs:12-122,125-286`
- **Evidence:** 237 identical lines of ~400; duplicated `CallbackShared::settle`, `Drop`, accept loop, `serve_callback`, `wait_for_code`, forwarding wrappers; two near-identical `render_page` HTML templates (`:213-240` vs `:238-278`). `percent_decode` exists 3× (`http_util.rs:140-160`, `callback.rs:189-207`, `anthropic_callback.rs:216-232`).
- **Preserve:** Codex port 1455 + `/auth/callback` + dead-server fallback (`:8-9,48-54`); Anthropic port 53692 + `/callback` + IPv4/IPv6 `TcpSocket`, reuseaddr, error-details panel, `state` in `CallbackCode` (`:8-10,58-103,238-286`); invalid-escape behavior pinned by tests.

### EX-12 — PKCE and timestamp helpers
- **Files:** `phoenix-ai-oauth/src/oauth/openai_codex.rs:177-195` duplicates `pkce.rs:5-15` (`generate_pkce`, `random_bytes`) verbatim, though the same file already imports `pkce::base64url` at `:15`; Anthropic correctly uses `pkce::generate_pkce`. `now_ms()` duplicated at `anthropic.rs:197-205` and `xai.rs:304-311`.
- **Already deduped (false positive):** `validate_token_response` lives once at `phoenix-ai-types/src/oauth_token_fields.rs:85-134`; `agent-ai/src/oauth_token_bridge.rs:8-10` is a pure re-export.

### EX-13 — MCP tasks
- **Files:** `phoenix-mcp/src/tasks.rs` (450 lines) ↔ `phoenix-mcp-tasks/src/tasks/mod.rs` (477 lines), 0.94 normalized containment, identical first 10 lines and `pub mod service;`.
- **Wiring:** `phoenix-mcp/Cargo.toml:38` depends on `phoenix-mcp-tasks`.
- **Action:** keep `phoenix-mcp-tasks` as canonical; make `phoenix-mcp` re-export.

### EX-14 — Exact mirror test copies
- **Files:** `tests/test-named-files/phoenix-file-search/src/lib_tests.rs` ↔ `crates/plugins/tools/phoenix-file-search/src/lib_tests.rs` (SHA `F5A7C31E…`, 16,884 B); `matcher_tests.rs` pair (SHA `605D7CF7…`, 2,990 B).
- **Wiring:** crate copies wired via `#[path]` at `src/lib.rs:595-596`; zero references to `tests/test-named-files`.
- **Action:** delete mirror copies only.

### EX-15 — Identical Dockerfiles (intentional)
- **Files:** `deploy/Dockerfile` ↔ `deploy/Dockerfile.production`, both 43 lines, SHA `168F9E31…`.
- **Guard:** `scripts/production-build.test.mjs:11-12` asserts equality; compose and CI target `Dockerfile.production`.
- **Action:** keep; treat as drift-guard, not dead duplication.

### EX-16 — Frontend formatter duplication
- `countText`: canonical `lib/chat-shell.ts:75-78`; identical copies at `components/sections/CompletionSection.tsx:170-172`, `EffectsSection.tsx:110-112`, `ModsSection.tsx:94-96`, `HarnessLabSection.tsx:94-96`; variant `MemorySection.tsx:108-110`.
- `formatUptime`: byte-identical in `SystemMonitorSection.tsx:63-71` and `VitalsSection.tsx:85-93`.
- `formatGiB`: `SystemMonitorSection.tsx:36-40`, `VitalsSection.tsx:56-60`, `WorkspaceVitals.tsx:204-210`.
- `formatBytes`: `SystemMonitorSection.tsx:42-52`, `VitalsSection.tsx:67-78`, `FilesSection.tsx:31` (`fmtSize`).
- `fmtEpoch`: byte-identical `ForgeSection.tsx:44-47` and `WorkflowsSection.tsx:155-158`; plus `fmtIso`, `fmtEpochSafe`, `fmtCreatedAt`, `sessionTimestamp`, `stampText`, `SupervisorSection.fmtEpoch`.
- **Preserve:** distinct fallbacks (`"—"`, `"never"`, `"no timestamp reported"`, `"timestamp not readable"`); `SupervisorSection` treats `null` as never, `WorkflowsSection` treats `0` as absent; zero must render as zero.

### EX-17 — `TODO_STATUSES`
- **Files:** `lib/api.ts:3-4` and `lib/sse-reducer.ts:123-124`, both `new Set(["pending","in_progress","completed","cancelled"])`, each with a "mirrors the other" comment; consumed at `api.ts:458` and `sse-reducer.ts:527`.

### EX-18 — Plugin lifecycle boilerplate
- **Files:** `phoenix-api/src/plugin.rs:55-73`, `routes/company/mod.rs:28-59`, `phoenix-api-cognitive/src/cognitive/mod.rs:30-61`, `phoenix-api-collaboration/src/collaboration/mod.rs:34-65`, `phoenix-api-evolution/src/evolution/mod.rs:27-53`, `phoenix-api-governance/src/governance/mod.rs:31-62`.
- **Evidence:** `activate`, `deactivate`, `health_check` bodies byte-identical across all six `PhoenixPlugin` impls (hash-verified).
- **Canonical:** default trait implementations in `phoenix-plugin-sdk` or a declarative macro.

---

## 5. Logical duplication — full detail

### 5.1 API error and status mapping

| ID | Files | Duplication | Canonical |
|---|---|---|---|
| LG-01 | `phoenix-api-shared-helpers/src/lib.rs:16-26` ↔ `phoenix-api-parity-completion/src/lib.rs:31-50` | `require_workflows_read(state, principal)` — identical permission check; local copy's comment calls it "local equivalent … same observable behavior" | shared-helpers version (already re-exported at `phoenix-api/src/routes/mod.rs:55`) |
| LG-02 | `api-core/src/core/unification.rs:61-70`, `api-integrations/src/tool_permissions.rs:17-26`, `api-execution/src/execution/engines.rs:15-24`, `api-evolution/src/evolution/skills.rs:19-34,harness.rs:15-24` | 5× `Unavailable → 501 {"detail": public_message(), "unimplemented": true}`; harness variant uses `"error"` + `unimplemented_response(operation)`. `skills.rs:27-29` documents a prior infinite-recursion bug in one copy. | one `unimplemented_error(error)` in kernel using `ErrorProfile` |
| LG-03 | `api-cognitive/cognitive/proactive.rs:1002-1007`, `letta.rs:889-894`, `api-execution/execution/control_plane.rs:275-281`; canonical `api-kernel/src/lib.rs:1415-1417,1820-1832`, pinning test `:2101-2128` | 3 local `unavailable()` wrappers with hardcoded sentences; contracts diverge: proactive `{"error"}` 503, letta `{"detail"}` 501, control_plane inline `{"error"}` 503, parity_helpers `{"error","backend","durable"}` 503. Test at `:2102-2106` says "exact sentences/statuses come from the three duplicate wrappers". | `unavailable_with(ErrorProfile::…, message)` |
| LG-04 | `api-collaboration/collaboration/teams.rs:47-53`, `api-governance/governance/evidence.rs:29-35`, `goal_integrity.rs:20-26`, `api-execution/execution/control_plane.rs:283-289` | `error_response(message) -> 500 {"error": message}` ×3 and `api_err(error)` inline; canonical `api_error_json` at `kernel/src/lib.rs:838-840` bypassed | `api_error_json(StatusCode::INTERNAL_SERVER_ERROR, msg)` |
| LG-05 | `api-company-apex/src/apex.rs:448-461,2642-2655`, `api-company-enterprise/src/enterprise_pipeline.rs:42-55`, `enterprise_releases.rs:34-47`, `api-parity-completion/src/completion.rs:62-75`, `api-company-workforce/src/workforce_restart_recovery.rs:337-357` | 6 admin checks: `if !auth.is_enabled() && !principal.is_authenticated() { Ok(()) }` then role/permission check, else 403 route-specific message. Kernel primitive at `kernel/src/lib.rs:1690-1706`. | `require_admin(state, principal, Resource, message)` |
| LG-06 | `enterprise_pipeline.rs:57-62`, `enterprise_releases.rs:53-58`, `subagent_batches.rs:741-746` | 3 `ledger_for()` wrappers delegating to `kernel::parity_helpers::ledger_for` (`:1361-1371`); first two byte-identical | Direct call / `pub use` |
| LG-07 | `api-kernel/src/lib.rs:804-830` (`phoenix_error`), `:832-840` (`api_error`/`api_error_json`), `:1455-1473` (`map_error`), `:1850-1880` (`parity_style_error`), tests `:2131-2146` | 3 `PhoenixError→HTTP` mappers with overlapping arms but different JSON contracts; tests pin "detail and error bodies must never be merged" (`:2140-2145`) — managed seam, but literal match logic repeated 4× | `map_error_with(ErrorProfile, PhoenixError)` at `:1843-1848` |
| LG-08 | `api-integrations/src/commands.rs:398`, `api-parity-peer-ext/src/peer_network.rs:3945`, `api-parity-completion/src/completion.rs:2504-2508,2528-2532` | `body.get("error").or_else(|| body.get("detail"))` ×4 | `error_text(&Value) -> Option<&str>` |
| LG-09 | `phoenix-api/src/lib.rs:6144-6155`, `api-integrations/src/browser.rs:360-369`, `api-company-workforce/src/company_workforce.rs:3579-3588`; omissions at `collaboration/live.rs:54-56`, `cognitive/memory.rs:785` | `Sse::new → Cache-Control: no-cache → x-accel-buffering: no → response` ×3; 2 SSE endpoints omit headers entirely | `sse_response(stream, keep_alive)` |
| LG-10 | `collaboration/groups.rs:2730-2740`, `execution/projects.rs:2498-2508`, `execution/workflows.rs:1433-1443` | `event_json` with same 7-field envelope; first two byte-identical, third swaps `actor` for `node` | `ledger_event_json(&impl EventRowFields)` |
| LG-11 | `api-governance/governance/contracts.rs:456-466` ↔ `api-parity-ext/src/goals_ext.rs:38-47` | `contract_json` projection of `GoalContract`; identical 6 fields, governance adds `updated_at` (92% similarity) | One serializer or document intentional subset |
| LG-12 | 7 crate roots (see summary table) | Identical `pub use phoenix_api_kernel::*; pub use parity_helpers::*;` facade boilerplate | One `route_prelude` module |
| LG-13 | `letta.rs:41-43`, `plan_mode.rs:49-51`, `core/policy.rs:312-314`, `core/unification.rs:51-53`, `phoenix-api/src/lib.rs:2301-2303`, `group_coordination.rs:882`, `subagent_batches.rs:830`, `enterprise_pipeline.rs:88`, `plan_mode.rs:1152-1154`, `completion_engine.rs:147-149` | `owner_of(principal) = principal.id.to_string()` ×4, `default_memory_confidence() = 0.5` ×2, `now_seconds()` ×3, `canonical_json()` ×2 (both delegate to `tool_ledger::canonical_json`) | kernel helpers at `:537,1357,852` |

### 5.2 Cross-cutting logical duplication

- **LG-14:** 455 `Utc::now().to_rfc3339()` calls vs 39 `now_rfc3339()` calls; canonical helper at `phoenix-utils/src/time.rs:6-8`. Evidence: `phoenix-api/src/lib.rs:1983,3866,4881`, `execution/projects.rs:336`, `workflows.rs:188`, `peer_repository.rs:413`, `phoenix-cli/ops/apply.rs:135`, `kanban.rs:122`. Caveat: `phoenix-api/Cargo.toml` lacks `phoenix-utils` dependency.
- **LG-15:** 39 remaining literal `{"error"…}`/`{"detail"…}` constructions in `phoenix-api` despite 75 `ErrorProfile` usages across hosts.
- **LG-16:** Usage parsing — `usage_guard.rs:26-96` (`usage_has_any_field`, `reported_total_or_sum`) vs `usage_marker.rs:94-127` (same names, `Option<i32>` domain); field lists at `usage_guard.rs:103-118`, `openai_completions/stream.rs:49-52`, `mistral/stream.rs:492`, `google_stream.rs:253-262`, `bedrock/events.rs:23-29`, `openai_responses_stream.rs:779-784`, mirrored by live `phoenix-models/src/adapters.rs:1777-1829`. Four `Usage` types: `agent-types::ai::Usage` (`ai/mod.rs:417-490`), `LegacyUsage` (`usage_marker.rs:17-92`), canonical `conversation::token_usage::Usage`, `phoenix_core::Usage` (`model.rs:208-220`). Preserve explicit reported-zero, i32 saturation/u64 exact fallback, Mistral's narrower guard, Bedrock's omitted cache counters, Anthropic 2-field guard.
- **LG-17:** Endpoint/URL resolvers — `config/endpoints.json:1-11` canonical; resolvers in `scripts/config.ps1:14-107`, `phoenix-endpoints.sh:9-72`, `phoenix-dev-url.mjs:7-25`, `qa-crud-smoke.ps1:21-42`, `tray.ps1:45-62`, `generate-endpoint-env.ps1:14-25`; hardcoded bypasses in `install.sh:22-27`, `deploy/phoenix.production.toml:15-16`, `.phoenix-agent-run.toml:7-8`, two Dockerfiles `:42`, drift checker `:32-70`.
- **LG-18:** Setup script duplication — config bootstrap ×4 (`setup.sh:43-53`, `setup.ps1:434-448`, `install.sh:59-65`, `install.ps1:100-106`); readiness/launch loops ×4 (`setup.sh:70-93`, `install.sh:67-83`, `install.ps1:108-123`, `setup.ps1:670-704`); shared-helper fetch ×2 (`install.ps1:41-58`, `install-surrealdb.ps1:39-56`). **Avoid false positive:** `setup.ps1` (30 KB source setup), `install.ps1` (6 KB release installer), `start.ps1` (WMI one-shot detach), `dev-backend.ps1` (watch loop), `setup.cmd` (3-line wrapper) have ≤11% overlap and different purposes.
- **LG-19:** Toolchain pins — `config/versions.json:2-5`; `rust-toolchain.toml:16-21`; `deploy/Dockerfile:4-5,9` and `Dockerfile.production:4-5,9`; `frontend/package.json:6,9`; `setup.sh:33`, `setup.ps1:416`; `winget/itsPremkumar.Phoenix.yaml:3,13` vs `release.yml:142-144`; CI re-parses versions.json in `hardcode-check.yml:28-38,44-49`, `production-verification.yml:31-38,140-147`, `release.yml:36-43,94-101`. Note `Cargo.toml:187-191` `rust-version = "1.82"` is an MSRV floor — keep.
- **LG-20:** `check-model-config.mjs --check` runs at `hardcode-check.yml:91-93` (after I6 at `check-model-config.mjs:327-372`) and again `production-verification.yml:42-46` → 3 hash recomputations per PR. `check-endpoint-drift.ps1` at `hardcode-check.yml:63` and `production-verification.yml:66-68` plus `-ReportOnly` via `verify-hardcodes.ps1:36`.
- **LG-21:** Secret/PII sweep rules — `verify-hardcodes.ps1:23-33` vs `check-endpoint-drift.ps1:140-151` (same 4 patterns, stricter regex + allowlists + `git grep -P`).
- **LG-22:** Frontend SSE frame decoding ×4 — canonical `lib/sse-reducer.ts:861-918` (`createSseDecoder`: TextDecoder, 1 MiB cap, `event`/`id`/`data`/`retry`, `push`/`finish`); `lib/swarm-events.ts:79-99`; `lib/external-alpha.ts:513-577` (`parseSseFrame` at `:550-577`); `lib/phoenix/sse.ts:117-134,167-184` (`decodeUpstreamFrames`, `encodeFrame` at `:84-88`). Preserve: decoder frame-size/`retry` caps; external-alpha `id`→`seq` folding and `stream.overflow/reset` gaps; swarm-events clean-EOF `onEnd`; phoenix/sse.ts `gap` frame for malformed runtime JSON.
- **LG-23:** Frontend envelope coercion — canonical `api-envelope.ts:13-62,111-132` (`asRecord`, `first`, `firstString`, `firstNumber`, `rows`, `optStr`, `optNum`, `optBool`); clones in `http.ts:114-123`, `bot-detail.ts:276`, `bot-capabilities.ts:99`, `teamops.ts:68`, `deliberation.ts:16`, wrappers `integration.ts:130`, `systemMonitor.ts:167`, list/map variants `completion.ts:544`, `intelligence.ts:172`, `harness-lab.ts:562`, `mods.ts:262`. Preserve `fallback:""` and `coerce:true` options; list variants return `null` not `[]`.
- **LG-24:** Timeouts/error sentences — `api.ts:24-32,56` (30s + 2s → "32 seconds"), `api-client.ts:261-303` (same policy opt-in), `http.ts:38-42` (60s, "s — the server may be busy."), mirrored in `tests/support/transitive-import-stubs.mjs:134-157`. Exact strings are asserted by `w2-api-timeout`, `w2-http-contract`, `w2-time-fallback` tests — do not unify text.
- **LG-25:** Backoff ceiling `30_000` — `sse-channel.ts:45-50,118-120`, `sse-reducer.ts:895`, `api-client.ts:278`. Only one `new EventSource` exists (`sse-channel.ts:133`) — **no duplicate EventSource lifecycle** (false positive avoided). `memory.ts:1000-1032` correctly uses `subscribeSseChannel`.
- **LG-26:** Tool verdict vocabulary — `phoenix/sse.ts:74-82` (`toolStatus`) vs `sse-reducer.ts:352-362` (`honestToolStatus`, used by `api.ts:7,348`). Preserve receipt-based `additional_kwargs` logic.
- **LG-27:** Duration formatters — `activity.ts:141-148` (ms), `war-room-model.ts:277-282` (ms), `network-wait-view.ts:72` (seconds), `SupervisorSection.tsx:66-70`, `KanbanSection.tsx:378`. Preserve distinct rounding/units.
- **LG-28:** Card status vocab ×4 — `kanban/src/domain/card.rs:6-125` (`CardStatus::of_column/parse/to_state`), `ticket-worker/worker_loop.rs:31-38,185-315`, `company-workspace/src/lib.rs:153,521-524`, `orchestrator/execution_hooks.rs:156-168` + `lib.rs:1405-1413`. Preserve aliases (`cancelled|skipped→Backlog`, `waiting_dependency|failed→Blocked`, `doing|working→InProgress`, `Failed→Blocked`, `Dropped→Done`, unowned `verifying→AwaitingVerification`).
- **LG-29:** Owner resolvers ×4 — see C-05; also facade `Store::new` at `compat/store/mod.rs:194-196,238-250` uses compile-time `LOCAL_OWNER_SCOPE`.
- **LG-30:** Cursor high-water-mark ×6 — `proactive_repository.rs:20-80,857-896,976-1180,1354-1400,1626-1766`; `audit_repository.rs:161-186`; `core.rs:4835-4867`; migrations 0024/0027/0028. Preserve `::` delimiter collision checks, never-rewind rule, allocation in same transaction.
- **LG-31:** Conflict classifiers — `connection/mod.rs:521-524` inline omits `concurrent transaction`/`too many concurrent` checks present in `:1439-1464`. Keep schema policy (6 attempts, `50*(n+1)` ms) distinct from transaction policy (4 attempts, jittered exponential).
- **LG-32:** Project DDL list repeated — `0004_core.surql:1227-1410`, `0015_project_domain.surql:4-84`, `0026_project_unification.surql:35-59`, and `migrations.rs:526-557` vs `:1432-1448` (identical 15-table list in production constant and test).
- **LG-33:** Kill-switch reads ×4 — `core.rs:227,942-950`, `task_dispatch.rs:26,395-412`, `bot_repository.rs:62,1015-1072`, facade `bots_agents.rs:284-306,853-864`, plus `phoenix-bot/src/domain/kill_switch.rs:5-17`. Separate `phoenix_estop` family must stay distinct.

---

## 6. Functional duplication — full detail

- **FN-01 Quota claims:** `lib/apex.ts:201,224-239` (`QUOTA_CLAIMS_PATH`, `loadApexMissionBudget`, `budgetRequest`) and `lib/model-menu.ts:119,228-250` (`loadQuotaClaims`, `claimsRequest`, `claimsListeners`). Both issue identical `fetch` with `Accept: application/json`, both self-start on import, both dedupe with a module-level promise → two network reads per page load. Preserve: apex applies `missionBudgets` via `positiveNumber()`/`refreshApexRungHints()` and does not notify; model-menu mutates `QUICK_KEY_PROVIDERS`/`KEY_PROVIDER_TIER_LABELS` and fires `notifyQuotaClaimsListeners()` in `finally`.
- **FN-02 Multimodal transport:** `lib/multimodal.ts:142-171` (`request`, `errorFromResponse` at `:120-140`) reimplements CSRF (`:144-150`) and `credentials/redirect` init (`:153-159`) from `api-client.ts:181-215`. Preserve raw error bodies/`MultimodalError` capability tags and abort → `DOMException("Request cancelled","AbortError")`.
- **FN-03 Unwired clients:** `lib/model-providers.ts:19,53-60` (`configureProvider`) duplicates live `api.ts:717-741` (`configureProviderCredentials`) used at `Composer.tsx:23,1339` and `SettingsSection.tsx:36,918,943,1092`; zero importers of `model-providers.ts`. `lib/model-discovery.ts:22-23,106,123,142` has zero importers anywhere.
- **FN-04 Automation management surfaces:** `automations/automations.rs:10-90`, `automations/router.rs:28-127`, `cron_tool.rs:125-406`, `api-integrations/src/cron.rs:30-…`, `api-parity-rest/src/scheduled.rs:21-62,203,882-…` — four management surfaces over the same services and two parsers. Preserve tool hints in error output vs JSON `hint` field.
- **FN-05 Checkpoints:** `connection/mod.rs:245-255,1238-1270` (engine barrier), `storage-persistence/.../checkpoint.rs:20-357`, `storage-artifacts/.../checkpoint/mod.rs:6-33`, `storage-continuity/.../checkpoint_routes.rs:17-178`, `api-execution/execution/checkpoints.rs:30-49` and `projects.rs:1845-1910`, migration 0024 `:36-52`. Keep stores distinct; unify `CheckpointRow {kind: Git|Workflow|EngineBarrier}` and route handlers. Preserve BAD_REQUEST vs NOT_FOUND distinction.
- **FN-06 Recovery machines:** `run_recovery.rs:1-233`, `persistence/recovery.rs:1-90`, `subagents/recovery.rs:9-84`, `orchestrator/lib.rs:909-1028`. **Do not merge implementations** — different inputs (idempotency receipts, lineage, parked verification, explicit rows); extract only a shared vocabulary enum.
- **FN-07 Backup manifests:** `storage-backup/src/backup/mod.rs:29-89,190-255` vs `storage-persistence/src/persistence/backup.rs:12-119` — two structs named `BackupManifest` with disjoint fields; legacy has adapter conversions. Rename legacy to `PersistedBackupManifest`; preserve `backup_id`, `artifact_files_count`, `deny_unknown_fields`, checksum rename-not-recompute.

---

## 7. Component and UI duplication — full detail

- **UI-01 Dialogs:** Canonical `components/ui.tsx:317-388` (`Modal`) + `lib/a11y.ts:80-172` (`useFocusTrap`, `useScrollLock`). Near-duplicate backdrop/role/header/close markup: `chat-shell/NewProjectDialog.tsx:92,113`, `bots/BotDetailPanel.tsx:50-86,265`, `sections/FolderPicker.tsx:35-36,63-69`, `WorkspaceSheet.tsx:48,114`, `TranscriptSearch.tsx:27-110`, `ConversationGoalPanel.tsx:91-93,191-192`, `chat-shell/OmnisearchModal.tsx:65-102,144-149`, `ModelMenu.tsx:242`, `FreeCatalogMenu.tsx:219`, `InsertMenu.tsx:214`, `sections/MessagesSection.tsx:4340-4504`. Preserve right-drawer vs centered vs command-palette layouts; `OmnisearchModal` `autoFocus=false`; `FolderPicker` `props.open` rather than mount.
- **UI-02 Dismissal:** 13 implementations at `ApexModePicker.tsx:133-141`, `NavTabs.tsx:278-288`, `ModelMenu.tsx:139-146`, `FreeCatalogMenu.tsx:162-169`, `InsertMenu.tsx:113-119`, `chat-shell/Menu.tsx:30-34`, `chat-shell/BotDropdownMenu.tsx:64`, `chat-shell/ProjectDropdownMenu.tsx:106`, `UpdateControl.tsx:65`, `ReasoningEffortPicker.tsx:84-121`, `bots/ActiveBotPicker.tsx:86`, `sections/NotificationsBell.tsx:85-99`, `ThreadSidebar.tsx:280`. Preserve `NavTabs` clearing active search (`:287-288`), focus restoration in menus, pointer-down detection in `ReasoningEffortPicker`, palette-specific Escape precedence in `MentionsComposer`/`Composer`.
- **UI-03 Async states:** primitives at `ui.tsx:59-77` (`EmptyState`), `:79-94` (`ErrorBox`), `:391-406` (`SkeletonList`), `:424-454` (`LoadingRows`), `:465-501` (`UnavailableNotice`). Local re-inventions: `sections/WorkforceSection.tsx:66-88` (`useAsync`, used 17× at `:91,211,215,291-292,356-357,431-432,485-487,562,702,711,717`), `SystemMonitorSection.tsx:18-31` (`FetchOutcome`/`attempt`), `AgentStatusPanel.tsx:22-30,71,115,171`, `bots/BotCreateDialog.tsx:39`, `bots/BotDetailView.tsx:108`, `bots/BotGallery.tsx:158-159`, `chat-shell/BotSubagentPresetControl.tsx:30`, `bots/BotModelConfigPanel.tsx:221`, `sections/DelegatedWorkPanel.tsx:14,69`, `sections/ProjectInspectorSection.tsx:519,601,687,782`. Preserve `idle`, `retrying`, partial-data-with-incomplete semantics.
- **UI-04 Dead shims:** `components/LionPet.tsx:1-3` re-export of `lion-pet/LionPet.tsx` (unused; `ChatView.tsx:77` imports directory directly); `lib/lion-pet.ts:1-3`; `components/ToolGroup.tsx` and `agent-ui/SubagentCard.tsx` unused while `agent-ui/AgentToolBlocks.tsx:224` has local `OtherToolGroup` and `SwarmBoard.tsx:15` mentions SubagentCard only in a comment.
- **UI-05 `WorkspaceView`:** hand-written union in `NavTabs.tsx:58` vs derived `(typeof WORKSPACE_VIEW_IDS)[number]` in `lib/workspace-view.ts:94`; comment at `NavTabs.tsx:50-57` notes parity hazard; `workspace-nav.test.mjs` parses quoted tokens to keep in sync. Preserve placement rule for "completion engine" view relative to sentinel/effects/reliability tail.

---

## 8. API and backend duplication — full detail

See §5.1 (LG-01…LG-13), C-03, EX-04…EX-06, EX-18. Additional verified facts:

- **Route collision scan:** 1,540 route registrations, 1,540 distinct `(METHOD, path)` keys. Complementary-method pairs are intentional: `/api/agents` (`phoenix-api/src/lib.rs:404` GET ↔ `parity-rest/agents_ext.rs:191` POST); `/api/apex/sessions/{session_id}` (`company-apex/apex.rs:57` GET ↔ `parity-ext/apex_tail.rs:29` DELETE); `/api/arena/runs` (`parity-ext/arena_ext.rs:25` POST ↔ `parity-rest/office.rs:78` GET); `/api/bots/{bot_id}/state` (`company_workforce.rs:50` GET ↔ `workforce.rs:36` POST); `/api/companies/{slug}` (DELETE vs GET); `/api/goals/contracts` (POST vs GET); `/api/groups/by-project/{project_id}` (GET vs POST); `/api/harness/runs` (GET vs POST); `/api/mcp/config` (PUT/PATCH vs GET); `/api/memory` (GET/POST vs DELETE); `/api/recipes/{name}` (PUT vs GET); `/api/skills/tiers/quarantine` (POST vs GET). `/api/live` duplicates at `frontend.rs:160,251` are `#[cfg(test)]` fixtures. `/api/skills/workshop/distil` vs `distill` are deliberately different spellings.
- **Wiring:** all 19 API crates are `phoenix-api` dependencies merged via `phoenix-api/src/lib.rs:328-334,536-557` and `routes/parity/mod.rs:38-65`; none is an orphan. The stale `phoenix-api-parity` comment at root `Cargo.toml:6-9` refers to a crate that no longer exists on disk.

---

## 9. Data and state duplication — full detail

| ID | Duplicated data | Canonical / action |
|---|---|---|
| DT-01 | 4 `Usage` types (see LG-16) | canonical `conversation::token_usage::Usage` + `usage_marker` |
| DT-02 | `WorkspaceView` union ×2 | import from `lib/workspace-view.ts` |
| DT-03 | `BackupManifest` ×2 | keep `storage-backup`; rename legacy DTO |
| DT-04 | Model catalog: `ai-types/src/models_generated.rs:40-4420` (4,545 lines), `config/models.toml` (4.3 MB), `config/generated/model-catalog.json` (6.5 MB), `model-pricing.json` (1.1 MB) | TOML authority + generated JSON; retire compile-time blob. Preserve `shadow` alias logging (`transports.rs:33-39`), hash verification, legacy `schemaVersion:1` fallback |
| DT-05 | Generated JSON caches | **Intentional** — hash-gated by `catalog-manifest.json:2-27` and `scripts/generate-model-config.mjs:26-40,497` |
| DT-06 | 4 owner constants (LG-29) | `configured_owner()` |
| DT-07 | 10 frontend async read states (UI-03) | `useAsyncRead` |
| DT-08 | Env keys — `OPENROUTER_API_KEY` at `.env:3`, `.env.example:10`, `config/secrets.example.env:9`; `PHOENIX_SURREAL_PASSWORD` at `.env:20` (commented duplicate) and `:23`, `.env.example:55`, `config/secrets.example.env:24`, `phoenix.toml.example:79,90` | one template per domain; remove duplicate commented key at `.env:20`; preserve shell-export precedence and `PHOENIX_ENV_FILE` |

---

## 10. Architecture and structural duplication — full detail

### AR-01 — Over-fragmented storage crates
19+ crates under `crates/platform/storage/`. `facade/src/lib.rs:38-140` and `surrealdb/src/lib.rs:20-132` each contain the **same 63-line `pub use repositories::…` list**. Every repository crate repeats `pub use phoenix_storage_contracts::*; pub use phoenix_storage_core_repos::*;` (`company-repos/src/lib.rs:6-21`, `evolution-repos:6-17`, `governance-repos:6-15`, `memory-graph:6-12`, `memory-records:5-18`, `misc-repos:5-31`, `swarm-repos:5-14`, `work-repos:5-21`). Thin wrappers: `attachments/src/lib.rs:1-6`, `backup/src/lib.rs:1-5`, `live/src/lib.rs:1-8`, `continuity/src/lib.rs:5-7`, `records/src/lib.rs:4`, `persistence/src/lib.rs:5-6`, `schema/src/lib.rs:4-11`, `surreal-engine/src/lib.rs:1-12`.
- **Recommendation:** collapse to 3–4 crates (engine+schema+records, repository impls, facade/compat), retaining all `phoenix_storage_surrealdb::*` paths via a single re-export module. `#![allow(dead_code, ambiguous_glob_reexports)]` is load-bearing.

### AR-02/03 — Inert characterization layers
- `phoenix-scheduler/src/kernel/{mod,schedule,evaluate,dispatch,supervisor,job,features}.rs` — "Phase 1 defines data only… nothing changes a running loop"; 13 inert `SchedulerFeature` hooks.
- `phoenix-orchestrator/src/claim_service.rs:1-174` and `execution_hooks.rs:1-324` — inert signatures with no callers.
- **Action:** cut over or delete after porting policy data into canonical implementations; do not keep two parallel type universes.

### AR-04/05 — Stale architectural comments
- `phoenix-ai-providers/Cargo.toml:8` claims "Standalone workspace root: intentionally not registered in the root Cargo.toml" — false; root `Cargo.toml:47` lists it as a member and `phoenix-agent-ai/Cargo.toml:17` depends on it.
- Root `Cargo.toml:6-9` describes `phoenix-api-parity` as an excluded in-progress duplicate — the crate does not exist on disk.

### AR-06 — Unreachable-crate architecture gate drift
`crates/kernel/phoenix-arch-tests/baselines/g8-unreachable-crates.json:1-8` lists 5 crates (`phoenix-agent-terminal-ui`, `phoenix-arch-tests`, `phoenix-cli`, `phoenix-events`, `phoenix-workflow`). Manifest-edge scan of 168 members finds 10 zero-dependent members; missing from baseline: `phoenix-context-management`, `phoenix-file-search`, `phoenix-outbound-proxy`, `phoenix-sanitization`, `phoenix-sdk-types`. Gate implementation at `tests/integration/phoenix-arch-tests/gates.rs:113-141` and `crates/kernel/phoenix-arch-tests/src/gates.rs:944-959`. **Action:** regenerate baseline / declare in `unwired-crates.toml`; keep the crates.

### Intentional, keep
`phoenix-workflow` (excluded, PA-08 policy reference), `phoenix-events`, `phoenix-cli` (binary), `phoenix-arch-tests` (gate harness), `phoenix-file-search` (has `main.rs`), `phoenix-downloader` (built at `release.yml:124`), `frontend/src-tauri` (excluded), `extract_cfg_tests` (fixture).

---

## 11. Styling and design duplication — full detail

Only 4 `.css` files exist; no duplicated CSS rule blocks were found. Styling is React component/token based (`lib/theme.ts`). The real duplication is:
- **ST-01** Terminal colors ×3 (EX-02 / `color_support.rs`).
- **ST-03** Unit formatters in monitor surfaces: `formatGiB` ×3, `formatBytes` ×3, `formatUptime` ×2 (EX-16). Consolidate into `lib/format-units.ts` with a `fallback` option, preserving compact `0G`/`x.xG` glyphs vs `GiB`, and `"—"`/`"unknown"`/`"0 B"` fallbacks.
- **ST-02** Repeated dialog/loading/empty markup (UI-01/UI-03) rather than CSS duplication.

---

## 12. Dependency and configuration duplication — full detail

### CF-01 — Two `reqwest` major versions
Workspace `Cargo.toml:388` = `0.12` with `native-tls`; `0.13` with `rustls` in `provider-contracts/Cargo.toml:20`, `agent-ai:29`, `ai-oauth:11`, `ai-providers:23`, `ai-utils:19`. Two HTTP stacks compiled with different TLS backends.

### CF-02 — Unused workspace dependencies
`Cargo.toml:251` (`phoenix-outbound-proxy`), `:335` (`phoenix-file-search`), `:336` (`phoenix-sanitization`), `:340` (`phoenix-context-management`), `:341` (`phoenix-sdk-types`) — no member manifest consumes them via `.workspace = true`. Keep while crates remain members, or remove declarations and crates together.

### CF-03 — Deleted `llm.yaml` authority references
`llm.example.yaml` and `llm.schema.json` deleted; still copied by `setup.sh:44`, `setup.ps1:8,438`, `install.sh:59`, `install.ps1:100`; referenced by `phoenix.toml.example:9-18`, `config/defaults/service.toml:7`, and drift allowlist `'^llm(\.example)?\.yaml$'` at `check-endpoint-drift.ps1:34,52,59,66,85`; comments at `.env:2`, `.env.example:4`, `config/secrets.example.env:5,8`. Current authority is `config/models.toml` / `config/providers.toml` per `docs/CONFIGURATION.md:1`.

### CF-04 — LLM config authority and generated caches
`config/models.toml:1-18,24-38` (8,874 `[[models]]`, 172,650 lines) and `config/providers.toml:1-22` (205 providers) are authorities; generated JSON mirrors are hash-gated derived artifacts (`catalog-manifest.json:2-27`). Verified counts: 8,874 canonical ids = 8,874 catalog records = 8,874 price keys. The "≈201 default pairs" claim in older docs refers to `phoenix.toml:201,208` line numbers, not pairs — not reproducible. Legacy inline tables explicitly marked backward-compatible at `phoenix.toml.example:918-935`, `deploy/phoenix.production.toml:5-11,44-54`, `config/operator/models.example.toml:1-13`.

### CF-05 — Declarative schemas
`config/qa/config-schema.json:60-107` is generated from `phoenix-config/src/config_schema.rs:31-55` and interpreted by `scripts/config-schema-check.mjs:52-80` — intentional. `config/schema/{models,providers,operator}.schema.json` and `config/schemas/user-theme.schema.json` have distinct `$id`s — no byte-identical JSON duplicates found. Real overlap: env regex in `providers.schema.json:49` = JS validator ≠ Rust validator (see C-06).

### CF-06 — Docs status authority
`docs/STATUS.md:36,37,39` and `config/qa/status.json:19,20,22` contained hashes generated before the corresponding QA reports were committed (`plugin-reachability.json` SHA `f40fb465…`, `plugin-format-ledger.json` `32d8ff23…`, `delete-gate-check-all.json` `9868df0f…`). The tree was externally regenerated during this audit; re-verify with `node scripts/production-inventory.mjs`.

---

## 13. Testing duplication — full detail

### TS-01 — `tests/cfg` mirror archive
93 tracked files. `config/qa/mirror-manifest.json` (generated 2026-11-28T06:04:55Z) reports 573 mirrors, 2,077 test attributes, 52 owned, 10 at-risk, 4 `cargo_test_paths`, 78 `#[path]` attributes, 9,639 wired test names, 74 drift-allowlist patterns, triage M1=480/M2=0/M3=11/M4=68/M5=14. The manifest describes a larger tree than currently exists → stale relative to working tree. Many files are verbatim source copies renamed `_tests.rs`, e.g. `phoenix-api-core/src/core/threads.rs` ↔ `tests/cfg/crates/phoenix-api/src/routes/threads_tests.rs`, `group_graph_repository.rs` ↔ `group_graph_repository_tests.rs`, `phoenix-security/src/ssrf.rs` ↔ `ssrf_tests.rs`. Triage M1–M5 with DELETE GATE evidence; port unique tests before deletion.

### TS-02 — `tests/test-named-files`
43 tracked files, zero references anywhere. 41 are unique tests for crates with no source tree (`phoenix-ansi-escape`, `phoenix-diagnostics`, `phoenix-file-watcher`, `phoenix-keyring-store`, `phoenix-tcp-tunnel`, `phoenix-terminal-detection`) or `phoenix-memory/advanced-source/*`. `phoenix-agent-types/src/ai/tests.rs:1-189` and `incident/classify_tests.rs:1-381` contain test names found in **zero** live sources (e.g. `service_tier_eligibility_matches_ts`). **Keep as sole surviving archive.**

### TS-03 — Empty wired `.rs` files
`phoenix-agent-types/src/ai/tests.rs` (wired at `ai/mod.rs:835-837`), `phoenix-agent-types-incident/src/incident/classify_tests.rs` (wired at `classify.rs:753-755`), `storage-records/src/records/browser_runs.rs` (wired at `records/mod.rs:11`), `model-providers/src/providers/local_inference.rs` (wired at `providers/mod.rs:28`), `phoenix-python/src/lib.rs` (crate root). First two are gutted copies whose content survives only in TS-02. Rehydrate; do not delete files without removing `mod` declarations.

### TS-04 — Frontend fetch mocks
`tests/unit/auth-session.test.mjs:20-26`, `utility-approvals.test.mjs:21-27`, `phoenix-transport.test.mjs:30-49`, `phoenix/phoenix.test.mjs:583-591`, `dedup-transport-options.test.mjs:25-40`, `support/transitive-import-stubs.mjs:119-125`; inline variants `w2-api-timeout.test.mjs:46-93`, `w2-http-contract.test.mjs:38-106`, `file-write-honesty.test.mjs:166-198`. Preserve call-shape differences (`{path,init}` vs `{url,init}`), restore styles, and `window`/`PHOENIX_API_URL` save/restore.

### TS-05 — TS→data-URL loader
Shared helper `tests/support/test-modules.mjs:12-30`. Clones in ~100 unit tests: `auth-session.test.mjs:7-13`, `utility-approvals.test.mjs:6-15`, `phoenix-transport.test.mjs:6-24`, `dedup-transport-options.test.mjs:11-17`, `w2-http-contract.test.mjs:11-15`, `file-write-honesty.test.mjs:16-38`, `apex.test.mjs:31-33`, `activity.test.mjs:15-18`, `chat-request-error.test.mjs:29-48`, `completion.test.mjs:31-33`, `integration.test.mjs:40-42`, `harness-lab.test.mjs:27-29`, etc. Preserve rewrite whitelists and Lucide ESM path.

### TS-06 — Near-duplicate TUI integration tests
`tests/integration/phoenix-agent-terminal-ui/{nightly_command,telemetry_command,skills_menu,factory_command,esc_repeat_ladder,plugins_command,speed_footer}_headless.rs` — 0.70–0.87 containment. Share harness, keep distinct scenarios.

### TS-07 — G8 baseline drift (see AR-06)

---

## 14. Dead code and unnecessary redundancy — full detail

See C-07, EX-03, EX-07, EX-08, EX-14, DC items in summary table. Additional:

- **DC-03** Unreferenced frontend files (import-graph verified across `src`, `tests`, `scripts`): `components/ThemeController.tsx:1-51` (theme application actually in `lib/theme.ts`), `components/ToolGroup.tsx`, `agent-ui/SubagentCard.tsx:37,60`, `lib/utils.ts:1-6` (`cn` unused), `lib/phoenix/view-ids.ts:1-20`, `components/LionPet.tsx:1-3`.
- **DC-04** `phoenix-ai-types/src/registry.rs` zero importers; `phoenix-ai-providers/src/stream.rs` dead copy.
- **DC-06** `phoenix-model-providers/Cargo.toml:25` unused dependency on `phoenix-agent-ai` — removing it eliminates the only path by which the A-stack provider registry enters the live graph.
- **DC-07** `frontend/src/lib/model-providers.ts` and `model-discovery.ts` unwired.
- **DOC-01** `docs/STATUS.md` hash staleness (CF-06).
- **DOC-02** `docs/DUPLICATE_FEATURES_REPORT.md:8-17` claims "ZERO groups" and "already harvested every byte-identical copy" without a historical banner — contradicted by EX-01…EX-14 in the current tree. Add banner or update verdict; keep evidence.
- **DOC-03** `docs/PHOENIX_BUILD_FIX_REPORT.md:3,9-16` claims "Agent … WORKING", "doctor PASS" (2026-11-17) vs `docs/STATUS.md:8,25` "Not production-ready". Add banner.
- **DOC-04** `docs/BUILD_SPEED_MASTER_PLAN.md:24`, `BUILD_SPEED_IMPROVEMENT_PLAN.md:39,77,114`, `BUILD_OPT_RESULTS.md:26,46,89`, `CORE_PROBLEM_ANALYSIS.md:80-81,132` claim boa `fuzz` removed; current `Cargo.toml:370-372` explicitly keeps it and `SAFE_TO_REMOVE_ANALYSIS.md:84,112` marks removal RETRACTED. Annotate as superseded by PA-12.
- **DOC-05** `LLM_MODEL_CONFIG_DUPLICATION_REPORT.md:44`, `LLM_MODEL_CONFIG_DUPLICATION_FULL_INVENTORY.md:30,333-334`, `MODEL_CONFIG_CONSOLIDATION_PLAN.md:958` describe `config/qa/mirror-triage.json` as existing; it does not, and `PLUGIN_MIGRATIONS.md:57-59` records its removal. Update or banner.
- **DOC-06** Deleted `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` still cited by `docs/DUPLICATION_MERGE_PLAN.md:11,116`, `DUPLICATION_REMAINING_REPORT.md:12,125`, `LLM_MODEL_CONFIG_DUPLICATION_FULL_INVENTORY.md:7,462,538`, `PLUGIN_MIGRATIONS.md:3`, `scripts/qa-delete-gate.ps1:4`, and source files `phoenix-kanban/src/services/policy_hooks.rs:2`, `phoenix-scheduler/src/lib.rs:608`, `kernel/mod.rs:3`, `orchestrator/src/{execution_hooks.rs,claim_service.rs}:2`. Replace with `docs/STATUS.md` + git-history note.
- **DOC-08** `docs/CONFIGURATION.md:5-7` says "historical audit/plan docs were removed" yet 41 `.md` files remain in `docs/`. Narrow wording to the removed root-level files.
- **Intentional historical docs (keep):** `HONEST_STATUS.md`, `QA_FINDINGS.md`, `FULL_SYSTEM_VERIFICATION_REPORT.md`, `PRODUCTION_READINESS_PLAN.md`, `SESSION_LEDGER_2026-11-17.md`, `DUPLICATION_MERGE_PLAN.md`, `DUPLICATION_REMAINING_REPORT.md` — all carry explicit historical banners.

---

## 15. Cross-feature duplication — full detail

- **XF-01** `{"detail"}` vs `{"error"}` wire contract hand-rolled across backend handlers (LG-02…LG-08) and normalized in frontend (`api-envelope.ts`, `multimodal.ts`, `phoenix/sse.ts`). One shared contract per surface; dual-emission during migration.
- **XF-02** Owner resolution duplicated across storage engine, schema constants, config JSON, facade, project handlers, subagents, war rooms (LG-29 / C-05).
- **XF-03** SSE contracts: backend emits anti-buffering headers in 3 places and omits them in 2 (LG-09); frontend has 4 frame decoders (LG-22) and one `EventSource` (correct). One `SseContract` per side.
- **XF-04** Model catalog data in Rust embedded blob + TOML authority + 2 generated JSON files, read by Rust and frontend (DT-04).
- **XF-05** Time formatting duplicated in Rust (455 raw calls) and frontend (`fmtEpoch` ×2, `fmtIso`, `fmtEpochSafe`, `fmtCreatedAt`, `sessionTimestamp`, `stampText`, `fmtDuration` ×2).
- **XF-06** Authorization checks duplicated across kernel, shared-helpers, and 6 route families (LG-01/LG-05).
- **XF-07** Toolchain/endpoint config duplicated across shell scripts, Dockerfiles, CI, and Rust config validator (LG-17/LG-19).
- **XF-08** Secret/PII sweep rules duplicated across two QA scripts (LG-21).

---

## 16. Recommended shared modules and components

| Shared module | Consolidates | Notes |
|---|---|---|
| `phoenix_api_kernel::parity_helpers` (exists) | C-03, EX-04…EX-06, LG-01, LG-06 | Delete local copies, keep re-exports |
| `phoenix_api_kernel::{ErrorProfile, map_error_with, unavailable_with, api_error_json, sse_response, error_text}` | LG-02…LG-09, LG-15 | Preserve all status/code/sentence variants as named profiles |
| `phoenix_provider_contracts::{events, cost, usage_marker}` | EX-09, EX-10, LG-16 | Bridge at `phoenix_core::Usage` boundary |
| `phoenix-model-providers` + `phoenix-models` | C-01 | Only provider runtime; A-stack becomes facade |
| `KanbanService` + `ClaimService` + `ExecutionHooks` | C-02 | All divergence as policy data |
| `phoenix-scheduler` kernel + `SchedulerFeature` | C-04 | All grammar/catch-up/backoff/terminal policies as options |
| `AuditReadRepository` + `configured_owner()` + `phoenix_project_*` | C-05 | Staged attested cutover |
| `phoenix_utils::time::now_rfc3339` | LG-14 | Add `phoenix-utils` dep to `phoenix-api` |
| `scripts/config.ps1` bootstrap + `config/endpoints.json` resolvers | LG-17, LG-18 | Generated variants stay derived |
| One Rust validator rule library + JS CI wrapper | C-06 | Preserve JS-only hash/ledger checks |
| `frontend/src/lib/{format-units,format,time,api-envelope,sse-body,tool-verdict,timeout-policy,workspace-view,quota-claims}.ts` | EX-16, EX-17, LG-22…LG-27, FN-01, UI-05 | Preserve exact published strings |
| `frontend/src/components/ui.tsx` + `lib/a11y.ts::{Modal,Drawer,Popover,useDismissable,useAsyncRead}` | UI-01, UI-02, UI-03 | Keep layout-specific variants |
| `frontend/tests/support/fetch-harness.mjs` | TS-04, TS-05 | Support both fetch styles |
| `phoenix-tui-render::support::color` | EX-02, ST-01 | Re-export from `phoenix-tui` |

**Doctrine:** do not abstract merely because code looks similar. Only consolidate where responsibility, behavior, requirements, and future evolution match. Every distinct status code, JSON field, error sentence, timeout, reconnect policy, cron grammar extension, backoff curve, dead-letter threshold, owner scope, and formatter fallback must become a named option or an explicitly exempted adapter.

---

## 17. Files recommended for consolidation

- **Replace with re-export:** `phoenix-api-parity-completion/src/lib.rs:60-201`; `phoenix-api-shared-helpers/src/lib.rs:51-62`; `phoenix-api/src/lib.rs:4341-4692,5149-5153`; `phoenix-ai-types/src/registry.rs`; `phoenix-ai-providers/src/stream.rs`; `phoenix-tui/src/style/color.rs`; `phoenix-agent-terminal-ui/src/{daemon_client,direct_transport,keybindings}.rs`; `phoenix-superagent-integrations/src/integrations/ids.rs` (make child public, re-export from parent).
- **Move to canonical crate:** `encrypt_channel_secret`/`decrypt_channel_secret` → `phoenix-api-kernel`; `consolidation_service`/`model_detector` → shared factory; `phoenix-mcp/src/tasks.rs` → `phoenix-mcp-tasks`.
- **Unify implementations:** A-stack provider modules → facade over B-stack (staged); scheduler parsers/loops → `phoenix-scheduler` kernel; card stores/execution cores → `KanbanService`/`execute_verified_claim_inner`; audit/project/owner paths → canonical repositories; frontend API/SSE/format helpers.
- **Collapse crates:** ~19 storage crates → 3–4, preserving historical paths.

---

## 18. Files potentially safe to remove

| File(s) | Gate |
|---|---|
| `phoenix-agent-terminal-ui/src/{daemon_client,direct_transport,keybindings}.rs` | Unreferenced — verify `cargo check -p phoenix-agent-terminal-ui` |
| `crates/examples/plugins/composition/profile.toml` | Byte-identical to referenced copy; zero references |
| `tests/test-named-files/phoenix-file-search/src/{lib_tests,matcher_tests}.rs` | Crate copies are wired |
| `phoenix-ai-types/src/registry.rs` | Zero importers |
| `phoenix-model-providers` unused `phoenix-agent-ai` dependency | Zero source references |
| `phoenix-ai-providers` provider modules | Only after G1–G6 + 2-release canary |
| Legacy `project_*` DDL/mirrors | Only after 0026–0029 attestation + dual-read window; no destructive 0030 yet |
| Legacy `SurrealCoreStore::append_audit` | Only after routing consumers to `AuditReadRepository` |
| 93 `tests/cfg` mirrors | Only after M1–M5 triage + unique-test porting |
| Unreferenced frontend files (§14) | After import-graph recheck |
| Stale root `Cargo.toml` `phoenix-api-parity` comment | Doc-only |

**Do not delete:** `phoenix-workflow` (policy-documented PA-08), generated caches, drift-guarded Dockerfiles, empty wired files without removing `mod` declarations, `config/qa/*` evidence ledgers, historical docs with banners.

---

## 19. Prioritized refactoring roadmap

### Priority 1 — Critical (bugs, inconsistent behavior, major maintenance)
1. **C-07** — Delete 1,772 dead lines in `phoenix-agent-terminal-ui`. *Why:* zero-risk immediate win. *Tests:* `cargo check -p phoenix-agent-terminal-ui --all-targets`.
2. **C-03 / EX-04…EX-06** — Replace copied API helpers with kernel `pub use`. *Why:* ledger/state/error envelope drift. *Tests:* route smoke + kernel characterization.
3. **C-06 / CF-03** — Fix validator divergence and stale `llm.yaml` bootstrap. *Why:* CI/runtime disagree; fresh installs fail. *Tests:* `check-model-config.mjs`, Rust validator tests, clean-dir setup dry run.
4. **EX-05** — Move duplicated AES-GCM helpers to kernel. *Why:* crypto format change must be atomic. *Tests:* encrypt/decrypt round-trip + AAD golden vector.
5. **AR-06** — Regenerate G8 baseline / declare 5 undeclared zero-dependent crates. *Why:* gate currently misreports.

### Priority 2 — High-impact repeated business logic
6. **C-01** — Provider-stack convergence P0→P6. *Tests:* provider equivalence G1–G6, AgentCard golden JSON ×3, ACP method-by-method.
7. **C-02** — One card store + one execution core via policy hooks. *Tests:* restart/owner/WIP/dependency/event/lease/cancel/settlement/auto-review parity.
8. **C-04** — Scheduler kernel cutover. *Tests:* 40+ equivalence tests (DST, seconds/`L`, catch-up, batches, re-arm, B1–B6, E1–E5).
9. **C-05** — Storage dual-read/write migrations. *Tests:* two-owner isolation, cursor monotonicity, DDL checksum, backup attestation.
10. **LG-16** — Single `Usage` model + field-list helpers. *Tests:* explicit-zero/absent usage golden cases per provider.

### Priority 3 — Duplicate components, services, utilities
11. EX-01/02/13 module shims · 12. EX-07/08 registry/stream facades · 13. Frontend shared modules/components (LG-22, UI-01/02/03, EX-16/17, FN-01/02) · 14. LG-14 adopt `now_rfc3339` · 15. TS-04/05/06 test harnesses.

### Priority 4 — Structural/architectural
16. AR-01 collapse storage crates · 17. AR-02/03 inert layers · 18. LG-01…LG-08/LG-12/EX-18 API prelude · 19. CF-01/02 align `reqwest`, prune unused deps.

### Priority 5 — Styling, config, docs, cleanup
20. ST-01/03 formatters · CF-01/02/LG-19/20/21 version pins, CI gates, sweep rules · DOC-01…DOC-08 status/banners · AR-04/05 comments · TS-01/03 mirror triage and test rehydration.

**Stop condition for every wave:** `cargo check --workspace --all-targets -j 1`, frontend `tsc` + tests, drift/reachability/parity gates, `phoenix doctor` 0 Fail, route smoke, and soak where applicable. Any red gate reverts that wave's commit.

---

## 20. Final code quality assessment

**Strengths.** An unusually strong governance apparatus: DELETE GATE protocol, mirror manifest, plugin reachability checker, drift/reachability/parity gates, characterization and equivalence tests, explicit policy registries. Most duplication is known and documented. Canonical implementations exist for nearly every family. Route surfaces are collision-free. Generated artifacts are hash-pinned.

**Weaknesses.** The gap between "canonical added" and "legacy removed" is very wide: a second provider runtime, a second card store, a second execution core, six cron parsers, nine tick loops, two audit paths, two project schemas, four owner resolvers, ~1,800 lines of dead byte-identical module copies, 136 mirror test files, and multiple contradictory status documents. Two validators disagree on config validity. Several setup scripts point at deleted files.

**Target state.** Achievable without breaking behavior, but only through the existing doctrine: characterize → add canonical → add adapters → prove equivalence → deprecate → shim → flag off → warn → delete, with every distinct status code, JSON field, error sentence, timeout, backoff curve, policy threshold, and plugin ID preserved as a named option.

**Coverage statement.** All top-level directories, all 168 workspace manifests, all source extensions, all scripts/CI/deploy/seed/config/docs were examined; whole-repo exact-hash and normalized near-duplicate detection were run. No builds, tests, or runtime smoke were executed; static wiring verification only. **No source files were created, modified, or deleted by this audit** (this report file was created at the user's explicit request after the audit concluded).

---

## Appendix A — Global equivalence test inventory

- **Scheduler (40+):** `equiv_parser_p1_dst_spring_missing_hour`, `equiv_parser_p3_seconds_and_l`, `equiv_catchup_off_skips_overdue`, `equiv_max_parallel_jobs_2_of_3`, `equiv_phase_preserving_rearm`, `equiv_rearm_before_execute_qa122`, `equiv_run_now_manual_bypasses_receipt`, `equiv_backoff_b1…b6`, `equiv_terminal_e1_ten_failures`, `equiv_terminal_e4_unwind_clean`, `equiv_plugin_ids_both_registered`, `equiv_plugin_no_global_ticker`.
- **Work (15):** `card_store_restart_preserves_cards_events_wip_recurring`, `workspace_projection_rebuilds_read_only_from_store`, `cards_and_effects_are_owner_scoped`, `wip_create_and_move_parity`, `dependency_gate_parity`, `event_kind_and_id_adapter_parity`, `lease_expiry_fences_both_execution_cores`, `cancellation_request_stops_executor_without_retry`, `guardian_rejection_parks_task`, `swarm_settlement_runs_once_after_claim`, `auto_review_gate_and_budget_parity`, `dead_letter_record_recover_and_ledger_verdict`, `cooldown_and_autodisable_parity`, `interrupted_effect_is_not_replayed`, `health_probes_report_staleness_not_false_healthy`.
- **Storage:** two-owner isolation, audit cursor monotonicity, DDL checksum tamper at boot, backup validate/restore round-trip, recall ranking golden, project event sequence, migration checksum.
- **API/config:** route registry, all error bodies/statuses, Rust/CI/JS validation parity, defaults value parity, discovery precedence, toolchain agreement.
- **Frontend:** timeout sentences, tri-state formatter fallbacks, SSE reconnect backoff, both mock styles.
- **Protocol:** ACP method-by-method under both transports, AgentCard golden JSON ×3, A2A Python tests.
- **Governance:** negative controls for every gate, mirror non-loss, plugin-format ledger, status doc consistency.

## Appendix B — Risk register / sign-off decisions

1. Catch-up ON vs OFF both preserved (recommend: do not unify).
2. `run_now` wording bug pinned, not fixed during consolidation.
3. Unused error variants retained for API compatibility.
4. Dependency gate sets and WIP rules are per-caller hooks.
5. `card-{seq}` IDs retained for reads one release after cutover.
6. Estop strictly higher priority than fleet kill switch.
7. Governance effect status vocabulary mapped, not overwritten.
8. `{"detail"}` vs `{"error"}` wire shapes never merged without dual-emission.
9. Header-bearing SSE loops are an intentional exception to `EventSource`.
10. Lean defaults cannot be flipped until S0 cfg-gating lands.
11. Generated JSON config caches are hash-gated derived artifacts — do not hand-edit.
12. `phoenix-workflow` exclusion is a policy decision (PA-08), not dead-code evidence.
