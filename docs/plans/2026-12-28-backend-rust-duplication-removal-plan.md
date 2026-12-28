# Backend Rust Duplication Removal Plan (`crates/`, `jscpd`)

**Date:** 2026-12-28  
**Base Revision:** `081a7f6313870a5c03ddbaee54437fdcac14d52c` (branch `codex/deduplicate-support-surfaces`)  
**Scope:** Full backend Rust workspace under `crates/` (175 crates, 2,178 scanned `.rs` files, 1,036,636 lines, 6,829,488 tokens).  
**Companion Plans & Authorities:**
- [Frontend Duplication Removal Plan](./2026-12-28-frontend-duplication-removal-plan.md)
- [Cross-Repo jscpd Remediation Plan](./2026-12-27-jscpd-duplication-remediation-plan.md)
- [Phoenix Duplication Register](../consolidation/DUPLICATION-REGISTER.md)
- [Safest Full Cleanup Plan](../consolidation/SAFEST-FULL-CLEANUP-PLAN.md)
- [Old AI Provider Stack Shim Retirement Inventory](../consolidation/provider-shim-retirement.md)
- [Storage Duplication Audit](../consolidation/audits/storage-duplication.md)
- [API & Plugins Duplication Audit](../consolidation/audits/api-plugins-duplication.md)

---

## 1. Measured Baseline (`jscpd 5.4.4`)

All scans were executed on `crates/` using `.jscpd.json` defaults (`minLines=5`, `minTokens=50`, `gitignore=true`), with each clone family run as a separate pass so every hit is attributable to its exact flag set:

| Pass | Command (`crates/` target) | Clones | Duplicated Lines | Line Dup % | Token Dup % | Composition |
|---|---|---:|---:|---:|---:|---|
| **Pass 1 — Exact** | `npx jscpd --format rust --reporters ai,json --summary --no-tips crates` | **6,757** | **68,879** | **6.64%** | **7.28%** | `6,757 exact` (`6,391` prod-to-prod, `302` test-to-test, `64` mixed; `42` touch excluded `phoenix-workflow`) |
| **Pass 2 — Type-2 Renamed** | `npx jscpd --format rust --reporters ai,json --ignore-identifiers --min-tokens 70 --no-tips crates` | **8,064** | **113,515** | **10.95%** | **11.19%** | `6,798 renamed` + `1,266 exact` |
| **Pass 3A — Type-3 Gap-Merged** | `npx jscpd --format rust --reporters ai,json --max-gap-lines 2 --no-tips crates` | **6,514** | **68,737** | **6.63%** | **7.28%** | `6,316 exact` + `198 similar (gap)` |
| **Pass 3B — Type-3 AST Similarity** | `npx jscpd --format rust --reporters ai,json --similarity 0.85 --no-tips crates` | **8,524** | **84,165** | **8.12%** | **9.01%** | `6,757 exact` + `1,767 similar (ast)` (non-test production functions) |

**Exact duplication distribution across architectural layers (unique merged duplicated lines per file):**

| Layer | Crates w/ Dup | Dup Files / Total | Unique Dup / Total Lines | Layer Dup % | Clone Refs |
|---|---:|---:|---:|---:|---:|
| `hosts` | 23 | 232 / 326 | 24,598 / 226,831 | 10.84% | 2,311 |
| `plugins/agents` | 7 | 82 / 140 | 13,500 / 74,960 | 18.01% | 1,067 |
| `platform/storage` | 22 | 127 / 282 | 11,549 / 114,932 | 10.05% | 1,021 |
| `plugins/desktop` | 12 | 200 / 367 | 11,346 / 153,927 | 7.37% | 803 |
| `contracts` | 10 | 51 / 113 | 6,772 / 53,921 | 12.56% | 411 |
| `plugins/models` | 3 | 41 / 80 | 4,549 / 40,783 | 11.15% | 286 |
| `plugins/tools` | 17 | 59 / 121 | 4,323 / 62,939 | 6.87% | 294 |
| `plugins/delegation` | 6 | 76 / 149 | 3,816 / 53,996 | 7.07% | 329 |
| `plugins/work` | 8 | 50 / 134 | 3,298 / 35,491 | 9.29% | 270 |
| `plugins/proactive` | 4 | 62 / 140 | 3,253 / 53,390 | 6.09% | 212 |
| `plugins/learning` | 4 | 44 / 68 | 2,599 / 29,856 | 8.71% | 157 |
| `kernel` | 7 | 50 / 97 | 2,474 / 47,417 | 5.22% | 162 |
| `plugins/scheduling` | 5 | 23 / 53 | 1,439 / 29,012 | 4.96% | 100 |
| `plugins/protocols` | 3 | 11 / 20 | 1,002 / 9,315 | 10.76% | 55 |
| `platform/security` | 3 | 21 / 67 | 576 / 18,999 | 3.03% | 35 |
| `platform/runtime` | 4 | 14 / 49 | 530 / 8,516 | 6.22% | 35 |
| `platform/durable` | 7 | 8 / 33 | 366 / 9,271 | 3.95% | 25 |
| Remaining layers (`verification`, `diagnostics`, `governance`, `speech`, `goals`, `integrations`) | 9 | 23 / 46 | 706 / 12,584 | 5.61% | 53 |

Out of 175 crates under `crates/`, **154 crates** contain at least one exact clone and **21 crates** have zero exact clones.

---

## 2. Non-Negotiable Safety Invariants

No refactor can be mathematically zero-risk, so this plan enforces **maximum engineering safety** through strict architectural and verification guardrails:

1. **Behavior-preserving extraction only.** No route path, HTTP status code, JSON response field, CLI flag, tool name, plugin ID, error code, wire serialization format, or database schema may change unless explicitly scoped and backed by a parity fixture.
2. **Characterization tests before edits.** Confirm passing unit/integration tests for every target crate before editing. If a duplicated block has no direct test coverage, add a pinning test first so regressions fail immediately.
3. **One canonical owner; respect the workspace DAG.** Before extracting a helper, verify `Cargo.toml` dependencies (`cargo tree -i <crate>`). Never introduce dependency cycles, never push plugin business logic into `crates/hosts/*` or `crates/kernel/*`, and never create parallel "misc utils" crates when a canonical owner (`phoenix-core`, `phoenix-security`, `phoenix-api-kernel`, `phoenix-api-shared-helpers`, `phoenix-provider-contracts`, `phoenix-provider-formats`, `phoenix-storage-contracts`) already exists.
4. **Preserve public paths with re-exports.** When consolidating cross-crate duplicates, keep `pub use <canonical>::<symbol>;` at historical call paths until all external callers are migrated and verified (matching the existing `phoenix-api-shared-helpers::parity_reexport_contract_tests` and `phoenix-api-execution::parity_compat` pattern).
5. **Strict Rust build & Clippy integrity.** Zero `#[allow(...)]`, zero `#[expect(...)]`, zero new `unsafe`, zero `.unwrap()`/`.expect()`/`panic!`/`todo!`/`unimplemented!` in production code, zero weakened assertions, and zero `#[ignore]` additions. Every touched crate must pass `CARGO_BUILD_WARNINGS=deny` and `cargo clippy --all-targets -- -D warnings`.
6. **External SurrealDB only & append-only migrations.** Never enable `kv-mem`, `kv-surrealkv`, or `embedded-db`. Never edit applied `.surql` migrations. Every storage refactor must pass `check-surrealql.ps1`, `check-table-literals.mjs --check`, and isolated external SurrealDB tests (`powershell/tests/Run-IsolatedDbTests.ps1`). Never build SurrealQL table names from untrusted runtime strings; use compile-time `const` or closed enum mappings.
7. **Respect managed retirement directions.** Never make new-stack crates (`phoenix-provider-contracts`, `phoenix-provider-formats`, `phoenix-model-providers`, `phoenix-models`) depend back on retiring old-stack crates (`phoenix-agent-ai`, `phoenix-ai-providers`, `phoenix-workflow`).
8. **Exact clones first; triage Type-2/Type-3 leads manually.** Never auto-merge `(renamed)` or `[~N ast]` hits. Skip and record with rationale whenever:
   - the two sides have different domain semantics despite identical control flow,
   - the sameness is intentional boilerplate (DTOs, config/palette tables, protocol enums, test fixtures),
   - the file is generated,
   - the extracted helper would require a vague name (e.g., `process_data`), or
   - the clone is shorter than ~10 lines and extraction would hurt clarity.
9. **Atomic single-family commits & serialized Cargo.** One duplication family per commit (independently revertible via `git revert <sha>`). Run one Cargo command at a time with `-j 1` and a short space-free `CARGO_TARGET_DIR` (via `PHOENIX_TARGET_DIR`, defaulting to `%TEMP%\phoenix-target`). Never bypass `lefthook` or `pre-push-gate.mjs` (`--no-verify` and `LEFTHOOK=0` are forbidden).
10. **Clean commit hygiene.** Never commit secrets, live operator files (`phoenix.toml`, `.env`, `operator.toml`), machine paths, or scratch `jscpd` output directories. Always direct `jscpd --output` to `%TEMP%`.

---

## 3. Explicit "Do Not Refactor / Accept With Rationale" Register

Do **not** waste effort or risk regressions on these jscpd hits; track them as deliberate exclusions or architectural retirements:

| Target | Exact Dup Lines | Classification | Action / Rationale |
|---|---:|---|---|
| `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` | 3,694 (80.9%) | **Generated data catalog** | Never hand-edit. Track under `DUP-15` (migrate remaining catalog reads to TOML authorities in `config/models.toml` / `config/providers.toml`, then retire generated file). |
| `crates/plugins/scheduling/phoenix-workflow/` | 675 (42 clones) | **Excluded orphan crate (`PA-08`)** | Excluded from workspace `Cargo.toml` and unreferenced by any host or plugin. Do not refactor; delete or archive in its own dedicated PR. |
| `crates/plugins/desktop/phoenix-tui-palette/src/palette/{themes.rs, tokens.rs}` | Type-2 renamed only | **Declarative palette tables** | Theme/color definitions intentionally repeat identical field layouts across themes. Skip in Type-2 triage. |
| `crates/platform/storage/phoenix-storage-schema/migrations/*.surql` | N/A | **Append-only DDL (`DUP-28`)** | Applied migrations are immutable history. Never edit or deduplicate applied `.surql` files. |
| `crates/plugins/desktop/phoenix-desktop-native/src/{linux,windows}/*` (OS syscall/FFI layers) | Partial | **OS-specific bindings** | Only extract purely OS-neutral state/math helpers; never unify platform syscalls behind fragile `#[cfg]` macros or new `unsafe`. |
| Alias route bindings (`health`, `ready`, `channels`, `agent-card`) & `307`/`501` shims | Low | **Intentional compatibility aliases (`API Audit Class 2/4`)** | Preserved by contract; never delete or collapse distinct compatibility paths. |

---

## 4. Phased Execution Plan (Lowest Risk -> Highest Risk)

### Phase 0 — Baseline Freeze & Harness Setup (Risk: None)

**Goal:** Ensure clean starting conditions and reproducible measurement without touching production code.

- [ ] **0.1 Worktree isolation:** Reconcile or keep untouched any in-progress local edits outside the active batch before starting backend commits.
- [ ] **0.2 Reproducible scoped scan command:** For every batch targeting `<paths>`, run:
  ```powershell
  $out = Join-Path $env:TEMP "phoenix-jscpd-batch"
  npx jscpd --format rust --reporters ai --summary --no-tips --output $out <paths>
  ```
  (Add `--max-gap-lines 2`, `--similarity 0.85`, or `--ignore-identifiers --min-tokens 70` only in the corresponding verification pass, matching the flags that discovered the clone.)
- [ ] **0.3 Verify baseline toolchain & isolated SurrealDB:** Confirm `cargo --version`, `git status --short`, and external SurrealDB reachability before DB-backed batches.

---

### Phase 1 — Test & Benchmark Scaffolding Deduplication (Risk: Very Low — Zero Production Runtime Risk)

**Target reduction:** ~1,500–2,000 duplicated lines across test-only targets.

- [ ] **Batch 1A — `phoenix-api` integration test bootstrap (~500+ lines):**
  - **Targets:** 11+ files under `crates/hosts/phoenix-api/tests/` (`autonomy_sentinel_integration.rs`, `bot_logs_integration.rs`, `bot_ownership_integration.rs`, `bot_control_verbs_integration.rs`, `bot_roster_reachability_integration.rs`, `bot_settings_reachability_integration.rs`, `bot_skills_workspace_integration.rs`, `crud_gap_routes_integration.rs`, `lifecycle_lif2_integration.rs`, `managed_subagent_integration.rs`, `war_room_lifecycle_integration.rs`, `workflow_approval_integration.rs`).
  - **Strategy:** Extract the duplicated 33–80 line `external_app()` isolated-SurrealDB router bootstrap into the existing `crates/hosts/phoenix-api/tests/support/` module (`support/external_app.rs`), parameterized only by `db_prefix: &str` and `extras_fn`. Keep external-SurrealDB assertion and per-test database cleanup identical.
  - **Verify:** `powershell/tests/Run-IsolatedDbTests.ps1` targeting `phoenix-api` integration tests + `cargo clippy -p phoenix-api --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 1B — `phoenix-agent-ai/src/stream.rs` duplicate unit tests (141-line gap + 89-line exact):**
  - **Targets:** `crates/plugins/agents/phoenix-agent-ai/src/stream.rs` (`#[cfg(test)] mod tests`, lines 89–321) vs `crates/plugins/agents/phoenix-ai-providers/src/stream.rs` (lines 164–440).
  - **Strategy:** `clamp_output_budget` and `estimated_input_tokens` already live canonically in `phoenix-ai-providers::stream` and are imported into `phoenix-agent-ai`. Verify every test case in `phoenix-agent-ai/src/stream.rs` already exists in `phoenix-ai-providers/src/stream.rs`; migrate any unique case to `phoenix-ai-providers`, then delete the redundant copy in `phoenix-agent-ai` while keeping thin facade-delegation tests.
  - **Verify:** `cargo test -p phoenix-ai-providers -j 1`; `cargo test -p phoenix-agent-ai -j 1`; `cargo clippy -p phoenix-agent-ai -p phoenix-ai-providers --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 1C — Desktop & provider unit-test harnesses (~850+ lines):**
  - **Targets:** `crates/plugins/desktop/phoenix-agent-terminal-ui/src/info_commands/tests.rs` (90-line exact / 102-line renamed), `crates/plugins/desktop/phoenix-agent-terminal-ui/src/view/layout_tests.rs` (359 dup lines, 35.3%), `crates/plugins/agents/phoenix-ai-providers/src/providers/faux/tests.rs` (382 dup lines, 33.2%), `crates/plugins/desktop/phoenix-tui/examples/light_bench.rs` vs `src/style/theme_mode.rs` (49-line exact).
  - **Strategy:** Extract private test fixture builders inside each `tests.rs` module (no assertion removal); import shared helper in `light_bench.rs` from `phoenix_tui`.
  - **Verify:** Scoped `cargo test` and `cargo clippy --all-targets -j 1 -- -D warnings` per touched crate.

- [ ] **Batch 1D — Specification & architecture gate tests (~700 lines):**
  - **Targets:** `crates/verification/specifications/mod.rs` (3× 37-line `sim=1.00` spec helpers + 47-line AST pair), `crates/kernel/phoenix-arch-tests/src/*` (505 dup lines).
  - **Strategy:** Extract parameterized assertion helpers inside `specifications/mod.rs` and `phoenix-arch-tests`; verify identical test counts before and after.
  - **Verify:** `cargo test -p phoenix-verification -j 1`; `cargo test -p phoenix-arch-tests -j 1`.

---

### Phase 2 — Verified Single-Owner Cross-Crate Exact Clones (Risk: Low — Mechanical Canonical Re-Export)

**Goal:** Eliminate high-confidence exact copies where the canonical owner and acyclic dependency edge already exist in `Cargo.toml`.

- [ ] **Batch 2A — `DUP-29 / F02` Channel-Secret Encryption (38-line exact clone):**
  - **Targets:** `crates/hosts/phoenix-api-execution/src/parity_compat.rs` (lines 18–55) and `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs` (lines 111–148).
  - **Canonical Owner:** `crates/platform/security/phoenix-security/src/credentials.rs` (already owns `decrypt_channel_secret`, which both crates already depend on).
  - **Strategy:** Move `encrypt_channel_secret` verbatim next to `decrypt_channel_secret` with unit round-trip tests pinning the exact AAD format (`phoenix-channel-credential:v1:{owner_id}:{provider}:{field}`) and JSON envelope keys (`algorithm`, `aad_version`, `nonce`, `ciphertext`). Replace both copies with `pub use phoenix_security::credentials::encrypt_channel_secret;`.
  - **Verify:** `cargo test -p phoenix-security -j 1`; `cargo clippy -p phoenix-security -p phoenix-api-execution -p phoenix-api-parity-rest --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 2B — Typed UUID Newtype Macro (`phoenix-core` <-> `phoenix-security`, 58-line exact clone):**
  - **Targets:** `crates/kernel/phoenix-core/src/ids.rs` (lines 5–62) and `crates/platform/security/phoenix-security/src/identity/principal.rs` (lines 8–65).
  - **Canonical Owner:** `phoenix-core` (`phoenix-security` already depends on `phoenix-core.workspace = true`).
  - **Strategy:** Export `#[macro_export] macro_rules! define_id_type` (or `id_type`) from `phoenix-core` using `$crate::IdParseError` and `$crate` / `::serde` / `::uuid` paths. In `phoenix-security::identity::principal`, `pub use phoenix_core::IdParseError;` and invoke `phoenix_core::define_id_type!(...)`. Preserve every trait impl (`Display`, `Debug`, `FromStr`, `Serialize`, `Deserialize`, `Default`, `PREFIX`, `simple`).
  - **Verify:** `cargo test -p phoenix-core -j 1`; `cargo test -p phoenix-security -j 1`; `cargo clippy -p phoenix-core -p phoenix-security --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 2C — Runtime Config Watch/Boot (`phoenix-config` <-> `phoenix-cli`, 44-line exact clone):**
  - **Targets:** `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs` (lines 515–558) and `crates/kernel/phoenix-config/src/runtime_config/watch.rs` (lines 708–751).
  - **Canonical Owner:** `phoenix-config::runtime_config::watch` (`phoenix-cli` already depends on `phoenix-config`).
  - **Strategy:** Expose the shared helper cleanly from `phoenix-config::runtime_config` and delegate from `phoenix-cli`.
  - **Verify:** `cargo test -p phoenix-config -j 1`; `cargo check -p phoenix-cli --no-default-features --locked -j 1`; `cargo clippy -p phoenix-config -p phoenix-cli --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 2D — `DUP-29 / F01` Remaining Goal/Task JSON & Shared API Kernel Helpers:**
  - **Targets:** Remaining `goal_json`/`task_json` duplicates between `crates/hosts/phoenix-api/src/lib.rs` and `crates/hosts/phoenix-api-kernel/src/lib.rs`, plus identical tool-registry helpers shared between `phoenix-api/src/lib.rs` (lines 12372–12411) and `phoenix-tools/src/lib.rs` (lines 11359–11397).
  - **Canonical Owner:** `phoenix-api-kernel` (for API serialization helpers) and `phoenix-tools` (for tool-registry helpers — never keep tool logic in `phoenix-api`).
  - **Verify:** `cargo test -p phoenix-api-kernel -j 1`; `cargo test -p phoenix-api-shared-helpers -j 1`; `cargo clippy -p phoenix-api -p phoenix-tools --all-targets -j 1 -- -D warnings`.

---

### Phase 3 — Intra-Crate Mechanical Deduplication in Domain Plugins (Risk: Low — Private Helpers Only)

**Goal:** Eliminate intra-crate copy-paste inside single plugin crates where no public API or cross-crate dependency changes. Execute one crate family per commit.

- [ ] **Batch 3A — Desktop & Terminal UI (`crates/plugins/desktop/*`, 11,346 dup lines):**
  1. `phoenix-agent-terminal-ui` (8,379 dup lines across 160 files; 585 intra-crate clones): start with `custom_message/refinement/{layout.rs, render_oracle.rs}` (57-line gap / 38-line exact), then sort files by `dup%` descending and extract private rendering/layout/event helpers module by module.
  2. `phoenix-desktop-control` (1,430 dup lines, 16.86%): dedupe `src/owner.rs` (413 dup lines) and reconcile `src/tools.rs` (lines 839–886) with `phoenix-tools/src/lib.rs` (lines 540–587, 48-line gap).
  3. `phoenix-tui-render` <-> `phoenix-tui`: consolidate color-support duplication (`support/color.rs` vs `terminal_workspace/color_support.rs`) into the canonical render crate.
  4. `phoenix-desktop-hud`: dedupe `paint.rs` (lines 743–775) vs `raster.rs` (lines 1180–1212, 33-line exact).
  5. `phoenix-desktop-native`: extract purely OS-neutral held-input state logic only; keep Linux/Windows syscall entrypoints separate.
  6. Remaining small TUI crates: `phoenix-tui-daemon-client`, `phoenix-tui-usage`, `phoenix-tui-transcript`, `phoenix-tui-code-preview`, `phoenix-tui-visual-debug`.

- [ ] **Batch 3B — Tools & Protocols (`crates/plugins/tools/*`, `crates/plugins/protocols/*`, 5,325 dup lines):**
  1. `phoenix-tools` (1,593 dup lines): dedupe `src/lib.rs` (1,458 dup lines, 109 clones) and `src/handlers.rs` (66-line & 61-line renamed handler scaffolds).
  2. `phoenix-browser` (649 dup lines): unify `src/lib.rs` (lines 542–585) and `src/session.rs` (lines 368–411, 44-line gap).
  3. `phoenix-environments` (216 dup lines, 20.32%): dedupe `src/lib.rs` (lines 446–477 vs 568–599 and sibling blocks).
  4. `phoenix-mcp` (559 dup lines; `servers/autovisualiser/mod.rs` 30-line `sim=1.00`), `phoenix-mcp-tasks`, `phoenix-voice`, `phoenix-file-search`, `phoenix-filesystem`, `phoenix-skills`, `phoenix-computer-use`, `phoenix-computer`, `phoenix-apply-patch`, `phoenix-multimodal`, `phoenix-office` (`record.rs`), `phoenix-unified-exec`, `phoenix-documents`, `phoenix-code-mode`.
  5. `phoenix-acp` (572 dup lines, 12.43%), `phoenix-channels` (394 dup lines, 10.97%), `phoenix-a2a` (36 dup lines).

- [ ] **Batch 3C — Learning, Proactive, Delegation, Work & Scheduling (`crates/plugins/{learning,proactive,delegation,work,scheduling,diagnostics,governance,goals,integrations}/*`, ~14,700 dup lines):**
  1. `phoenix-harness` (1,644 dup lines): dedupe `src/prompts.rs` (53-line gap / 36-line exact), `src/substrate/{codex.rs, opencode.rs}` (43-line gap), `src/benchmarks.rs` (31-line `sim=1.00`); then `phoenix-evolution`, `phoenix-learning`, `phoenix-research`.
  2. `phoenix-superagent` (2,112 dup lines; `engine/github.rs` 30-line `sim=1.00`) & `phoenix-proactive` (1,087 dup lines; `board_signals/{blocked.rs, stale.rs}` 39-line exact).
  3. `phoenix-swarm` (1,954 dup lines), `phoenix-subagents` (904 dup lines), `phoenix-orchestrator` (903 dup lines; keep `DUP-24/25` execution-contract boundaries intact), `phoenix-goal-engine`, `phoenix-fleet`, `phoenix-workforce`.
  4. `phoenix-bot` (809 dup lines; `api/handlers.rs` 26.2% + `learning/surrealdb.rs` 51-line `sim=1.00` & 39-line `sim=0.89`), `phoenix-company-workspace` (744 dup lines; respect `DUP-23` kanban write-path boundary), `phoenix-kanban` (`kanban.rs` 31-line AST), `phoenix-messages`, `phoenix-projects`, `phoenix-groupchat`, `phoenix-ticket-worker`, `phoenix-company`.
  5. `phoenix-scheduler` (521 dup lines), `phoenix-recipes`, `phoenix-scheduler-cron`, `phoenix-pipeline`, `phoenix-vitals` (170 dup lines, 14.51%), `phoenix-governance`, `phoenix-hooks`, `phoenix-evals`, `phoenix-decisions`, `phoenix-goals-core`, `phoenix-link`, `phoenix-speech`.

---

### Phase 4 — Provider Wire Formats & New Model Provider Stack (Risk: Medium — Wire Compatibility Critical)

**Target reduction:** ~6,000–8,000 duplicated lines across `phoenix-provider-formats`, `phoenix-model-providers`, `phoenix-models`, `phoenix-grounding`, `phoenix-usage-types`, `phoenix-model-config`.

- [ ] **Batch 4A — `phoenix-provider-formats` OpenAI-compatible core (4,298 dup lines, 24.80%):**
  - **Targets:** `crates/contracts/phoenix-provider-formats/src/formats/{openai.rs, databricks.rs, openai_responses.rs, anthropic.rs}`. (`databricks.rs` alone is 47.9% duplicated and already imports helpers from `openai.rs`.)
  - **Safety gate before edits:** Verify golden JSON serialization/deserialization unit tests covering every message role, tool call, tool result image/document block, reasoning effort, cache breakpoint, and response-stream event for OpenAI, Databricks, OpenAI Responses, and Anthropic.
  - **Strategy:** Extract a private `pub(crate)` `openai_chat_shared` submodule inside `phoenix-provider-formats/src/formats/` parameterized by a small `ChatFormatDialect` struct (e.g., Databricks vs standard OpenAI quirks). Keep all public module exports and wire payloads byte-identical.
  - **Verify:** `cargo test -p phoenix-provider-formats -j 1`; `cargo clippy -p phoenix-provider-formats --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 4B — `phoenix-model-providers`, `phoenix-models` & `phoenix-grounding` (4,549 dup lines):**
  - **Targets:** `crates/plugins/models/phoenix-model-providers/src/providers/{openai.rs, anthropic.rs, ollama.rs, mod.rs}` (2,540 dup lines; including 48-line gap between `anthropic.rs` and `ollama.rs`), `crates/plugins/models/phoenix-models/src/adapters.rs` (421 dup lines), `crates/plugins/models/phoenix-grounding/src/{plugin.rs, service.rs}` (46-line gap).
  - **Strategy:** Extract private `pub(crate)` HTTP/SSE request-execution and error-mapping helpers inside `phoenix-model-providers/src/providers/` (preserving provider-specific auth headers, retry rules, and error classification). Extract shared grounding helper inside `phoenix-grounding`.
  - **Verify:** `cargo test -p phoenix-model-providers -j 1`; `cargo test -p phoenix-models -j 1`; `cargo test -p phoenix-grounding -j 1`; `cargo clippy` with `-D warnings`.

- [ ] **Batch 4C — Usage & Contract Types (`phoenix-usage-types`, `phoenix-model-config`, `phoenix-sdk-types`, `phoenix-agent-types-incident`, `phoenix-agent-types-platform`, `phoenix-provider-types`):**
  - **Targets:** `crates/contracts/phoenix-usage-types/src/lib.rs` (36-line exact clone, 174 dup lines), `crates/contracts/phoenix-provider-types/src/lib.rs` (20/21 lines re-export overlap), plus small intra-crate clones.
  - **Strategy:** Extract private arithmetic/aggregation helpers; never break serde field names or wire representations.

---

### Phase 5 — HTTP API Hosts & Parity Surface Consolidation (`crates/hosts/*`) (Risk: Medium — Public HTTP & RBAC Contracts)

**Target reduction:** ~15,000–20,000 duplicated lines across 20 host crates.

**Extra safety gate for every Phase 5 commit:** Run `node scripts/endpoint-manifest.mjs --check` (or confirm zero unintended route/method/path diff) in addition to Cargo + clippy + API tests.

- [ ] **Batch 5A — Intra-file handler/DTO deduplication in top host hotspots:**
  - `crates/hosts/phoenix-api/src/lib.rs` (3,262 dup lines, 24.8% — including 43-line gap at lines 11908–11950 vs 12547–12592).
  - `crates/hosts/phoenix-api-collaboration/src/collaboration/{groups.rs, capability_mesh.rs, subagent_batches.rs}` (1,968 dup lines; `groups.rs` is 21.1% duplicated).
  - `crates/hosts/phoenix-api-parity-rest/src/projects.rs` (572 dup lines, 27.2%; 108-line AST `sim=0.90` at lines 1150–1358) and sibling parity-rest modules.
  - `crates/hosts/phoenix-api-execution/src/execution/{workflows.rs, projects.rs}` (1,676 dup lines; `workflows.rs` is 24.5%).
  - `crates/hosts/phoenix-api-company-apex/src/apex.rs` (861 dup lines, 14.5%), `phoenix-api-company-workforce`, `phoenix-api-company-core`, `phoenix-api-company-enterprise`.
  - `crates/hosts/phoenix-api-core/src/core/threads.rs` (492 dup lines, 17.7%), `phoenix-api-cognitive` (1,275 dup lines), `phoenix-api-integrations` (`command_handlers_fleet.rs` 41-line AST), `phoenix-api-evolution` (774 dup lines), `phoenix-api-governance` (449 dup lines).
  - `crates/hosts/phoenix-web/src/search/providers.rs` (492 dup lines, 28.0%; multiple 30–32 line `sim=1.00` search provider adapters).

- [ ] **Batch 5B — Cross-API-crate parity helpers via `phoenix-api-kernel` / `phoenix-api-shared-helpers`:**
  - **Targets:** 35 cross-crate clones between `phoenix-api-parity-ext` and `phoenix-api-parity-rest` (including `evolution_ext.rs` <-> `harness.rs` 34-line AST), plus shared pagination/error/RBAC/record-lookup helpers across `phoenix-api-parity-peer`, `phoenix-api-parity-peer-ext`, `phoenix-api-parity-completion`, `phoenix-api-governance`, `phoenix-api-execution`, `phoenix-api-collaboration`, `phoenix-api-cognitive`.
  - **Strategy:** Place genuinely generic HTTP/RBAC/error helpers in `phoenix-api-kernel` (re-exported through `phoenix-api-shared-helpers` with `parity_reexport_contract_tests` preserved). Never place feature-specific plugin business logic in `phoenix-api-kernel`.

- [ ] **Batch 5C — Host <-> Plugin/CLI glue (`phoenix-api`, `phoenix-cli`, `phoenix-host-composition`, `phoenix-supervisor`):**
  - **Targets:** `phoenix-api` <-> `phoenix-orchestrator` (24 cross clones), `phoenix-cli` <-> `phoenix-orchestrator` (13 cross clones), `phoenix-agent` <-> `phoenix-api`/`phoenix-cli` (21 cross clones), `phoenix-api-evolution/src/evolution/routes.rs` <-> `phoenix-cli/src/cognitive/evolution.rs` (45-line renamed), `phoenix-host-composition/src/usage.rs` <-> `phoenix-agent/src/runs_surface.rs` (52-line renamed).
  - **Strategy:** Keep business logic in the owning plugin crate (`phoenix-orchestrator`, `phoenix-agent`, `phoenix-evolution`); thin adapters in `phoenix-api` and `phoenix-cli` call the plugin service contract.

---

### Phase 6 — SurrealDB Storage Repositories & Compat Store (`crates/platform/storage/*`) (Risk: Medium-High — Persistence & Transactions)

**Target reduction:** ~8,000–11,500 duplicated lines across 19 storage crates.

**Mandatory prerequisites before every Phase 6 batch:**
1. Read `.agents/skills/phoenix-surrealdb/SKILL.md` and `.agents/skills/surrealql/SKILL.md`.
2. Run `powershell/qa/gates/check-surrealql.ps1`, `node scripts/centralization/check-table-literals.mjs --check`, and `powershell/tests/Run-IsolatedDbTests.ps1` after every batch.
3. Never modify applied `.surql` migrations or introduce dynamic untrusted SurrealQL string interpolation.

- [ ] **Batch 6A — Intra-repository parameterized queries & transactions (highest ROI, lowest risk):**
  1. `crates/platform/storage/phoenix-storage-work-repos/src/repositories/run_repository.rs`: Unify `append_agent_progress` (lines 600–708) and `append_agent_heartbeat` (lines 710–817, **109-line AST `sim=0.91`**) via a private `AgentNoteEventSpec { note_label, event_kind, message, max_notes_per_run }` helper.
  2. `crates/platform/storage/phoenix-storage-company-repos/src/company_project_recall.rs`: Unify the **3× 51-line `sim=1.00`** hybrid RRF search functions (`search_project_decisions_hybrid` and its two siblings at lines 172–222, 292–342, 576–626) using a closed enum / `const` SurrealQL query selector so table names stay static and pass `check-table-literals.mjs`.
  3. `crates/platform/storage/phoenix-storage-core-repos/src/repositories/{core.rs, unification.rs}`: Dedupe 68-line AST pair in `core.rs` (lines 1750–1892) and 35-line / 30-line `sim=1.00` pairs in `unification.rs`.
  4. `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/{proactive_repository.rs, evolution_repository.rs}`: Dedupe `proactive_repository.rs` (946 dup lines, 21.8%; consolidate the repeated task/dep/route writer pattern per Audit S-09 toward canonical core store) and `evolution_repository.rs` (40-line AST pair).
  5. `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/{graph_repository.rs, group_graph_repository.rs}`: Unify 36-line & 33-line `sim=1.00` AST pairs + 45-line renamed block.
  6. `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/{bot_config_repository.rs, runtime_config_repository.rs}`: Extract shared config-record CRUD helper (32-line exact clone).

- [ ] **Batch 6B — Cross-repository shared query/mapping helpers:**
  - **Targets:** Cross-crate clones linking `phoenix-storage-core-repos` <-> `phoenix-storage-evolution-repos` (28 clones), `phoenix-storage-company-repos` <-> `phoenix-storage-work-repos` (19 clones), `phoenix-storage-company-repos` <-> `phoenix-storage-swarm-repos` (13 clones), `phoenix-storage-evolution-repos` <-> `phoenix-storage-misc-repos` (11 clones), plus `phoenix-storage-memory-records`, `phoenix-storage-governance-repos`, `phoenix-storage-desktop-repos`, `phoenix-storage-continuity`, `phoenix-storage-persistence`, `phoenix-storage-live`, `phoenix-storage-attachments`, `phoenix-storage-backup`, `phoenix-storage-records`, `phoenix-storage-contracts`, `phoenix-surreal-engine`.
  - **Strategy:** Extract small typed helper functions in `phoenix-surreal-engine` or `phoenix-storage-contracts` (for owner-scoped lookup, cursor/limit clamping, `SurrealError` mapping, and transaction retry wrappers) where dependency edges already point downward.

- [ ] **Batch 6C — `DUP-27 / S-01..S-06` `phoenix-storage-facade` compat store (2,845 dup lines, 15.34%):**
  - **Targets:** `crates/platform/storage/phoenix-storage-facade/src/compat/store/{skills_learning.rs (43.3%), sessions_context.rs (26.2%), automation.rs, ops_channels.rs, threads_runs.rs}`.
  - **Strategy:** Follow `docs/consolidation/audits/storage-duplication.md`:
    - First eliminate duplicate inherent `impl Store` vs `impl <RepoTrait> for Store` delegation bodies by having inherent methods delegate directly to `<Self as RepoTrait>::method(...)` (or migrating callers directly to `SurrealRepositories` traits) — zero behavior change, immediate removal of dual-surface clones.
    - Never blindly delete the 31 audited live `unavailable()` stubs; only remove stubs proven dead with zero callers (`rg` + workspace `cargo check`).

---

### Phase 7 — Agent Core, Kernel, Runtime & Durable Platform (Risk: High — Core Execution & Startup)

**Target reduction:** ~5,500+ duplicated lines.

- [ ] **Batch 7A — `phoenix-agent` intra-crate modularization & dedupe (4,165 dup lines, 12.75%):**
  - **Targets:** `crates/plugins/agents/phoenix-agent/src/lib.rs` (3,122 dup lines, 17.0%) and `src/runs_surface.rs` (365 dup lines, 17.8%).
  - **Strategy:** Extract private internal helpers/submodules for repeated run-state transitions, event emission, and tool/model dispatch plumbing. Keep public `phoenix-agent` API and event stream semantics identical.
  - **Verify:** `cargo test -p phoenix-agent -j 1`; `cargo clippy -p phoenix-agent --all-targets -j 1 -- -D warnings`.

- [ ] **Batch 7B — Kernel, Security, Runtime & Durable crates:**
  - **Targets:** `phoenix-config` (868 dup lines; `lib.rs` 38-line AST pair, `owner.rs` <-> `versions.rs` 31-line AST), `phoenix-plugins` (721 dup lines), `phoenix-core` (208 dup lines), `phoenix-plugin-sdk` (109 dup lines), `phoenix-events` (53 dup lines), `phoenix-contracts` (10 dup lines), `phoenix-security` (488 dup lines), `phoenix-sandbox`, `phoenix-sandbox-proxy`, `phoenix-runtime`, `phoenix-runtime-install-context`, `phoenix-utils`, `phoenix-utils-absolute-path`, and `phoenix-durable-{core,ext,agent,storage,api,env,plugin}` (366 dup lines).
  - **Strategy:** Small mechanical intra-crate extractions; zero config-loading or security-policy behavior drift.

---

### Phase 8 — Legacy AI Provider Stack Consolidation / Retirement (`DUP-13..DUP-19`) (Risk: Highest — Active Stack Transition)

**Target reduction:** ~5,500–6,000 non-generated duplicated lines across `phoenix-provider-contracts`, `phoenix-ai-types`, `phoenix-agent-types`, `phoenix-ai-providers`, `phoenix-agent-ai`, `phoenix-ai-oauth`, `phoenix-ai-utils`.

- [ ] **Batch 8A — Canonical Event Stream Contract (`phoenix-provider-contracts` <-> `phoenix-ai-types` <-> `phoenix-agent-types`, 22 cross-crate clones, 375 span lines):**
  - **Targets:** `crates/contracts/phoenix-provider-contracts/src/events.rs` (432 dup lines, 53.5%), `crates/plugins/agents/phoenix-ai-types/src/event_stream.rs` (74/70/69-line gap clones + 72-line renamed), `crates/contracts/phoenix-agent-types/src/ai/mod.rs` (61-line exact clone).
  - **Dependency check:** `phoenix-ai-types` already depends on BOTH `phoenix-provider-contracts` and `phoenix-agent-types`.
  - **Strategy:** Make `phoenix-provider-contracts::events` (or generic `EventStream<T, R>`) the single canonical event-stream engine; adapt `phoenix-ai-types::event_stream` to wrap/re-export it with zero type breakage until `DUP-13` retirement completes.

- [ ] **Batch 8B — `phoenix-ai-providers` & `phoenix-agent-ai` disposition (3,965 + 296 dup lines):**
  - **Decision Gate (check `provider-shim-retirement.md` first):**
    - **Preferred path (retirement):** Complete the remaining migration steps in [Old AI Provider Stack Shim Retirement Inventory](../consolidation/provider-shim-retirement.md) (TLS builder unification `DUP-16`, Tier-2 wiremock parity `DUP-17`, Codex WS disposition `DUP-19`), then delete `phoenix-agent-ai` and `phoenix-ai-providers` outright — removing ~4,260 duplicated lines permanently without maintaining a dead stack.
    - **Interim path (only if retirement is deferred):** Extract private `pub(crate)` stream-dispatch helpers inside `crates/plugins/agents/phoenix-ai-providers/src/providers/` for the 59-line `sim=1.00` block shared across `bedrock/mod.rs`, `mistral/stream.rs`, `openai_codex_responses/mod.rs`, `azure_openai_responses.rs`, `openai_responses.rs`, `openai_completions/stream.rs`, and `anthropic/mod.rs`, plus `phoenix-ai-oauth` (834 dup lines) and `phoenix-ai-utils` (160 dup lines). Never add reverse dependencies from the new stack into the old stack.

---

### Phase 9 — Type-2/Type-3 Sweep, Register Sync & CI Ratchet Lock-In (Risk: Low-Medium)

- [ ] **9.1 Full 4-pass rescan:** Re-run Pass 1 (exact), Pass 2 (renamed), Pass 3A (gap), and Pass 3B (AST) on `crates/` with identical baseline flags; record exact before/after numbers.
- [ ] **9.2 Final Type-2/Type-3 triage:** Review remaining AST (`sim >= 0.85`, >=20 lines) and renamed (`--min-tokens 70`, >=25 lines) production hits; refactor genuine clones and document intentional skips.
- [ ] **9.3 Sync `DUPLICATION-REGISTER.md`:** Update every resolved `DUP-*`, `S-*`, and `F*` row with commit SHA and gate evidence.
- [ ] **9.4 Ratchet protection:** Establish a documented exact-clone threshold/baseline for `crates/` (exact pass only; never gate CI on unreviewed Type-2/Type-3 flags).

---

## 5. Mandatory Per-Batch Verification Protocol

### Per-Batch Iteration Loop (Fast, Scoped)
Run one Cargo command at a time (`$env:CARGO_TARGET_DIR = if ($env:PHOENIX_TARGET_DIR) { $env:PHOENIX_TARGET_DIR } else { Join-Path $env:TEMP "phoenix-target" }`):

```powershell
# 1. Confirm baseline before editing
cargo test -p <crate> -j 1

# 2. After refactoring a single duplication family
cargo fmt --all -- --check
$env:CARGO_BUILD_WARNINGS = "deny"
cargo check -p <crate> --all-targets --locked -j 1
cargo clippy -p <crate> --all-targets -j 1 -- -D warnings
cargo test -p <crate> -j 1

# 3. Re-run jscpd with the EXACT flags that found the clone (output to %TEMP%)
npx jscpd --format rust --reporters ai --no-tips --output "$env:TEMP\phoenix-jscpd-check" <touched-paths>
```

### Additional Mandatory Gates by Domain
- **Any SurrealDB / storage / API integration batch:**
  - `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-surrealql.ps1`
  - `node scripts/centralization/check-table-literals.mjs --check`
  - `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1`
- **Any HTTP API / route batch:**
  - `node scripts/endpoint-manifest.mjs --check`
- **Any CLI / feature-gated crate batch:**
  - `cargo check -p phoenix-cli --no-default-features --locked -j 1`
  - For any crate with optional features (`phoenix-tools`, `phoenix-codegraph`, `phoenix-documents`, `phoenix-runtime`, `phoenix-host-composition`), check both default and `--no-default-features` combinations touched.

### Pre-Push Full Workspace Verification (Before Every Push)
```powershell
$env:CARGO_BUILD_WARNINGS = "deny"
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
node scripts/qa/rust-bypass-check.mjs
node scripts/integrity/check-integrity.mjs
node scripts/qa/rust-strictness-ratchet.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/verify-hardcodes.ps1
node scripts/docs/check-docs.mjs
```
Then push cleanly through `lefthook` (`pre-push-gate.mjs`) without ever bypassing hooks.

---

## 6. Parallel Execution & Rollback Rules

- **Safe parallelism:** Only intra-crate batches with **disjoint crate paths** (e.g., Worker A on `phoenix-agent-terminal-ui`, Worker B on `phoenix-harness`, Worker C on `phoenix-browser`) may be edited in parallel.
- **Single-integrator rule:** Shared contract/kernel/helper crates (`phoenix-core`, `phoenix-security`, `phoenix-api-kernel`, `phoenix-api-shared-helpers`, `phoenix-provider-contracts`, `phoenix-storage-contracts`, `Cargo.toml`, `Cargo.lock`) are owned by one integrator sequentially.
- **Serialized shared resources:** Never run concurrent `cargo` commands or concurrent `Run-IsolatedDbTests.ps1` runs on this host.
- **Atomic rollback:** Every batch lands as a focused commit (`refactor(<scope>): dedupe <family>`). If any downstream regression appears, revert that single commit cleanly without disturbing sibling batches.

---

## 7. Complete Phase Mapping of All 154 Duplicated Backend Crates

Every crate with >=1 exact clone from the 2026-12-28 scan is accounted for below:

- **Excluded / Do Not Refactor (1):** `phoenix-workflow` (orphan excluded in `Cargo.toml`).
- **Phase 1 & 2 (Dedicated Verification/Arch Crates: 2, plus targeted cross-crate clones in later-phase crates):** `phoenix-verification`, `phoenix-arch-tests`, plus specific clones in `phoenix-api/tests`, `phoenix-agent-ai/src/stream.rs` tests, `phoenix-api-execution`, `phoenix-api-parity-rest`, `phoenix-security`, `phoenix-core`, `phoenix-config`, `phoenix-cli`, `phoenix-api-kernel`, `phoenix-api-shared-helpers`.
- **Phase 3 (Domain Plugins — 66 crates):**
  - *Desktop (12):* `phoenix-agent-terminal-ui`, `phoenix-desktop-control`, `phoenix-tui-render`, `phoenix-desktop-native`, `phoenix-desktop-hud`, `phoenix-tui`, `phoenix-tui-daemon-client`, `phoenix-tui-palette` *(exact only; skip Type-2 tables)*, `phoenix-tui-usage`, `phoenix-tui-transcript`, `phoenix-tui-code-preview`, `phoenix-tui-visual-debug`.
  - *Tools (17):* `phoenix-tools`, `phoenix-browser`, `phoenix-mcp`, `phoenix-voice`, `phoenix-environments`, `phoenix-file-search`, `phoenix-filesystem`, `phoenix-skills`, `phoenix-computer-use`, `phoenix-apply-patch`, `phoenix-multimodal`, `phoenix-office`, `phoenix-mcp-tasks`, `phoenix-computer`, `phoenix-unified-exec`, `phoenix-documents`, `phoenix-code-mode`.
  - *Protocols (3):* `phoenix-acp`, `phoenix-channels`, `phoenix-a2a`.
  - *Learning (4):* `phoenix-harness`, `phoenix-evolution`, `phoenix-learning`, `phoenix-research`.
  - *Proactive (4):* `phoenix-superagent`, `phoenix-proactive`, `phoenix-superagent-integrations`, `phoenix-superagent-core`.
  - *Delegation (6):* `phoenix-swarm`, `phoenix-subagents`, `phoenix-orchestrator`, `phoenix-goal-engine`, `phoenix-fleet`, `phoenix-workforce`.
  - *Work (8):* `phoenix-bot`, `phoenix-company-workspace`, `phoenix-kanban`, `phoenix-messages`, `phoenix-projects`, `phoenix-groupchat`, `phoenix-ticket-worker`, `phoenix-company`.
  - *Scheduling / Diagnostics / Governance / Goals / Integrations / Speech (12):* `phoenix-scheduler`, `phoenix-recipes`, `phoenix-scheduler-cron`, `phoenix-pipeline`, `phoenix-vitals`, `phoenix-governance`, `phoenix-hooks`, `phoenix-evals`, `phoenix-decisions`, `phoenix-goals-core`, `phoenix-link`, `phoenix-speech`.
- **Phase 4 (New Model/Provider Formats & Contracts — 11 crates):** `phoenix-provider-formats`, `phoenix-model-providers`, `phoenix-models`, `phoenix-grounding`, `phoenix-usage-types`, `phoenix-sdk-types`, `phoenix-agent-types-incident`, `phoenix-model-config`, `phoenix-agent-types-platform`, `phoenix-provider-types`, `phoenix-desktop-types`.
- **Phase 5 (HTTP API & CLI Hosts — 23 crates):** `phoenix-api`, `phoenix-cli`, `phoenix-api-parity-rest`, `phoenix-api-collaboration`, `phoenix-api-execution`, `phoenix-api-cognitive`, `phoenix-api-integrations`, `phoenix-api-company-workforce`, `phoenix-api-company-apex`, `phoenix-api-core`, `phoenix-api-evolution`, `phoenix-web`, `phoenix-api-parity-ext`, `phoenix-api-kernel`, `phoenix-api-governance`, `phoenix-api-company-core`, `phoenix-api-parity-peer-ext`, `phoenix-host-composition`, `phoenix-api-parity-completion`, `phoenix-supervisor`, `phoenix-api-company-enterprise`, `phoenix-api-parity-peer`, `phoenix-api-shared-helpers`.
- **Phase 6 (SurrealDB Storage — 22 crates):** `phoenix-storage-facade`, `phoenix-storage-work-repos`, `phoenix-storage-core-repos`, `phoenix-storage-evolution-repos`, `phoenix-storage-company-repos`, `phoenix-storage-misc-repos`, `phoenix-storage-contracts`, `phoenix-storage-memory-graph`, `phoenix-storage-swarm-repos`, `phoenix-storage-memory-records`, `phoenix-surreal-engine`, `phoenix-storage-governance-repos`, `phoenix-storage-live`, `phoenix-storage-continuity`, `phoenix-storage-desktop-repos`, `phoenix-storage-persistence`, `phoenix-storage-attachments`, `phoenix-storage-records`, `phoenix-storage-schema`, `phoenix-storage-backup`, `phoenix-storage-surrealdb`, `phoenix-storage-artifacts`.
- **Phase 7 (Agent Core, Kernel, Security, Runtime, Durable — 22 crates):** `phoenix-agent`, `phoenix-agent-eye`, `phoenix-config`, `phoenix-plugins`, `phoenix-core`, `phoenix-plugin-sdk`, `phoenix-events`, `phoenix-contracts`, `phoenix-security`, `phoenix-sandbox`, `phoenix-sandbox-proxy`, `phoenix-runtime`, `phoenix-runtime-install-context`, `phoenix-utils`, `phoenix-utils-absolute-path`, `phoenix-durable-core`, `phoenix-durable-ext`, `phoenix-durable-agent`, `phoenix-durable-storage`, `phoenix-durable-api`, `phoenix-durable-env`, `phoenix-durable-plugin`.
- **Phase 8 (Legacy AI Provider Stack Consolidation/Retirement — 7 crates):** `phoenix-provider-contracts`, `phoenix-agent-types`, `phoenix-ai-types` *(excluding `models_generated.rs`)*, `phoenix-ai-providers`, `phoenix-ai-oauth`, `phoenix-agent-ai`, `phoenix-ai-utils`.
