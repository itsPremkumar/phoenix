# Phoenix jscpd Duplication Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce Phoenix code duplication (jscpd exact-clone baseline: 10,642 clones, 135,466 duplicated lines, 7.85%) safely, starting with low-risk/high-confidence wins and ending with cross-layer architectural consolidation.

**Architecture:** Treat jscpd findings as leads, not auto-fix instructions. For each hotspot, confirm the canonical owner (per Phoenix AGENTS), extract only truly shared behavior into the existing owning module/crate, keep plugin/host/kernel/platform boundaries intact, and preserve behavior with existing tests plus targeted regression tests. No broad refactors; one small duplication family per task/commit.

**Tech Stack:** Rust workspace (`crates/*`), TypeScript/JavaScript frontend (`frontend/`), PowerShell/scripts (`scripts/`, `powershell/`), jscpd 5.4.4 (analysis only), Cargo fmt/clippy/check/test (`-j 1`, short `CARGO_TARGET_DIR`), frontend test/lint/typecheck scripts, PowerShell tests.

**Spec:** jscpd full-project scan report `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\jscpd-phoenix-report\jscpd-report.json` (scan 2026-12-27, excludes `node_modules/target/dist/.git/.worktrees/.zwork/.phoenix/agent-workspace/memory/build/...`; exact-clone mode, min 5 lines / 50 tokens). This plan is based on that measured output.

## Global Constraints

- **100% safety-first (behavior-preserving):** no functional/contract changes unless a task explicitly states and tests the contract change; default is refactor-only.
- **Phoenix AGENTS are authoritative:** follow `AGENTS.md` (no lint suppression, no unsafe shortcuts, no weakened tests/gates, no embedded DB, plugin-only backend feature architecture).
- **One source of truth:** before extracting, search for the existing owner/API; do not create parallel helpers/wrappers.
- **Boundary respect:** do not move feature logic into host/kernel/platform incorrectly; keep plugin SDK/host boundaries; no dependency cycles.
- **No blind deletion:** remove dead/duplicate code only when proven unused/duplicated and covered by verification.
- **Verification required per task:** run the narrowest relevant gates for touched scope; report exact commands and exit codes. Never claim success without running checks.
- **Cargo serialization:** one Cargo command at a time, `-j 1`, short space-free `CARGO_TARGET_DIR` (use repo-approved target dir). Ensure Cargo quiescence before push.
- **No secrets/live operator files committed:** never commit `phoenix.toml`, `.env`, `operator.toml`, or local scratch containing PII/paths.
- **Small commits:** one duplication family per commit; commit only verified scope; follow mandatory commit/push workflow when executing.

## Review Focus

- **Generated/fixture data mistaken as code duplication:** JSON/manifest/catalog fixtures (`tests/integration/phoenix-models/fixtures/catalog.v1.json`, `qa/plugin-reachability.json`) may be intentional; confirm generation/ownership before editing.
- **Cross-layer extraction creates wrong ownership/cycle:** moving shared code between `contracts/kernel/platform/plugins/hosts` can violate boundaries; verify crate dependency direction and public API impact.
- **"Same-looking" code with different semantics:** provider/OS-specific branches (desktop linux/windows, provider adapters) may look identical but diverge intentionally; compare behavior and tests before unifying.
- **Test dedupe weakens assertions:** helper extraction in tests can accidentally drop cases/inputs; keep assertion count/coverage equivalent or stronger.
- **Hidden consumers of duplicated functions:** duplicated blocks inside large files may have subtle local captures; run touched crate tests and `cargo clippy -D warnings` after each extraction.

## Dry-Refactoring Workflow (from jscpd official dry-refactoring skill, required)

For each duplication family:
- [ ] Run jscpd on the touched scope (`--reporters ai`, exact clones first). Use `--summary` for large scopes.
- [ ] Parse each clone pair (file + line range + kind). Prioritize exact clones, highest line count / highest `dup%` first.
- [ ] Read both fragments and list what differs. **Triage:** skip if intentional boilerplate/generated/semantically different/vague abstraction (< ~10 lines) or would need vague name; record reason.
- [ ] Choose strategy: extract function/module/constant, parameterize, template/base, unify near-miss gap, or merge similar-function skeleton (per clone kind).
- [ ] Apply minimal refactor; update all call sites (not just reported pair). Keep names clear.
- [ ] Re-run jscpd with same flags on touched scope; confirm clone removed / `dup%` down.
- [ ] Run relevant Phoenix gates for touched scope (fmt/clippy/tests as applicable). No weakened tests/gates.
- [ ] Commit one verified family at a time.

## Safety Workflow (applies to every task)

- [ ] **Before change:** identify owner module, callers, invariants, and existing tests; capture baseline jscpd count for the touched path.
- [ ] **During change:** make smallest mechanical extraction; keep names/signatures stable where possible; no unrelated cleanup.
- [ ] **Verify:** run formatter/check/lint/tests for touched scope; re-run jscpd on touched path and confirm clone count decreased or stayed justified.
- [ ] **Record:** note command, exit code, before/after clone count, and any intentionally accepted duplicate.

---

### Task 1: Baseline, exclusions, and measurement harness (no production refactor)

**Files:**
- Modify (only if needed): `.jscpd.json` (repo root) or a documented scan script under `scripts/qa/` (confirm existing convention first)
- Create: `docs/plans/` notes only if needed (no code changes required)

**Interfaces:**
- Consumes: jscpd report at `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\jscpd-phoenix-report\jscpd-report.json`
- Produces: reproducible scan command + agreed ignore set + baseline numbers per area

- [ ] **Step 1: Confirm canonical place for jscpd config/scripts**
  Run: `Get-ChildItem -Name .jscpd.json,package.json; Get-ChildItem scripts -Recurse -Filter *jscpd* | Select-Object FullName`
  Expected: shows whether config/script already exists; do not add a parallel config if one exists.

- [ ] **Step 2: Re-run baseline scan (exact clones) with documented excludes**
  Run: `npx -y jscpd@5.4.4 . --reporters console,json --output <temp>\opencode\jscpd-phoenix-report --ignore "**/node_modules/**,**/target/**,**/target-*/**,**/dist/**,**/.git/**,**/.worktrees/**,**/.zwork/**,**/.phoenix/**,**/agent-workspace/**,**/memory/**,**/build/**,**/.cargo/**,**/coverage/**,**/playwright-report/**,**/test-results/**,**/tmp/**,**/out/**,**/vendor/**,**/.superpowers/**,**/frontend/.pw-cache/**"`
  Expected: report generated; record total clones/dup%.

- [ ] **Step 3: Classify hotspots as code vs generated/data**
  Run: a small JSON summary script (node) over `jscpd-report.json` grouping by area/file.
  Expected: written list of "refactor", "intentional/generated", "defer/risky" candidates.

- [ ] **Step 4: Commit only if config/script was added**
  Run: `git add <specific files>` then `git commit -m "chore(qa): document reproducible jscpd duplication scan"`
  Expected: commit contains only scan config/docs; no production behavior change.

### Task 2: Remove scan noise / generated-file false positives (easy, safe)

**Files:**
- Modify: `.jscpd.json` or scan script selected in Task 1 (only)
- Optionally modify: `.gitignore`-aligned ignore docs only if needed

**Interfaces:**
- Consumes: Task 1 baseline and hotspot classification
- Produces: cleaner duplication signal (excludes cache/generated artifacts that must not be refactored)

- [ ] **Step 1: Add/confirm ignores for non-source noise**
  Targets to evaluate: `frontend/.pw-cache/**`, generated reports, large generated model catalogs/fixtures only if they are not source-of-truth.
  Expected: ignore list is minimal and justified.

- [ ] **Step 2: Re-run scan and compare totals**
  Run: same jscpd command from Task 1.
  Expected: lower/noise-reduced clone count; no source directories accidentally excluded.

- [ ] **Step 3: Verify no gate/config conflict**
  Run: `git diff -- <config files>` and ensure no CI/gate weakening.
  Expected: diff limited to jscpd scan configuration.

- [ ] **Step 4: Commit**
  Run: `git add <config file>; git commit -m "chore(qa): tighten jscpd scan excludes for generated noise"`

### Task 3: Frontend test duplication cleanup (easy)

**Files:**
- Modify: duplicated frontend unit tests under `frontend/tests/unit/*.test.mjs` (start with top clones)
- Create/Modify: shared test helper under `frontend/tests/unit/` or existing test util location (confirm existing pattern first)
- Test: touched `frontend/tests/unit/*` files

**Interfaces:**
- Consumes: existing test helpers/patterns in `frontend/tests/`
- Produces: shared setup/assert helpers used by duplicate-heavy tests

- [ ] **Step 1: Pick one small clone family**
  Start with: `frontend/tests/unit/bot-forge-client.test.mjs` ↔ `bot-smoke-client.test.mjs` / `bots-activity-client.test.mjs` or `chat-header-inspector.test.mjs` repeated setup blocks.
  Expected: one family (2-4 files) selected.

- [ ] **Step 2: Write/adjust a focused failing guard only if needed**
  If extraction risks behavior change, add/keep a test asserting the same scenario; otherwise rely on existing tests.
  Run: the specific test file(s) first.
  Expected: existing tests pass before refactor (baseline).

- [ ] **Step 3: Extract shared setup/helper with identical behavior**
  Implement minimal helper (factory/builders/fixtures) used by selected tests; keep test names/assertions intact.
  Expected: no assertion removed; duplication reduced.

- [ ] **Step 4: Run targeted frontend tests**
  Run: the repo's documented command for the touched unit tests (confirm in `frontend/package.json`), e.g. `npm --prefix frontend test -- <pattern>` or project equivalent.
  Expected: PASS, exit 0.

- [ ] **Step 5: Re-run jscpd for touched frontend tests**
  Run: `npx -y jscpd@5.4.4 frontend/tests/unit --reporters console --ignore "**/.pw-cache/**"`
  Expected: clone count/dup lines reduced for selected files.

- [ ] **Step 6: Commit**
  Run: `git add frontend/tests/unit/...; git commit -m "test(frontend): dedupe shared unit test setup"`

### Task 4: Rust test duplication cleanup (easy-medium, low runtime risk)

**Files:**
- Modify: selected duplicated tests under `tests/integration/...` and/or `tests/test-named-files/...`
- Create/Modify: existing test support modules/helpers in the same test crate/scope (confirm local conventions first)
- Test: touched Rust test targets only

**Interfaces:**
- Consumes: existing test harness/helpers in the touched crate/test suite
- Produces: reused test builders/setup functions; unchanged assertions

- [ ] **Step 1: Select one test family with clear mechanical duplication**
  Candidates: `tests/integration/phoenix-agent-terminal-ui/*` repeated setup, `tests/integration/phoenix-storage-surrealdb/task_dispatch.rs` repeated setup, or `tests/test-named-files/phoenix-memory/advanced-source/memory_types/*/tests.rs` repeated templates.
  Expected: one family chosen; avoid fixtures that are intentionally data-shaped.

- [ ] **Step 2: Baseline run for touched tests**
  Run: `cargo test -p <crate-or-test-target> <test_name_filter> -j 1` (with approved `CARGO_TARGET_DIR`).
  Expected: PASS (or record existing unrelated failure before touching).

- [ ] **Step 3: Extract helper/builders inside test scope**
  Keep assertions identical; prefer local `fn`/module helpers over new shared crates.
  Expected: less duplication, same test coverage.

- [ ] **Step 4: Run touched tests + fmt/clippy for touched crate**
  Run: `cargo fmt --all -- --check` (or scoped fmt if repo uses that), `cargo clippy -p <touched_crate> --all-targets -j 1 -- -D warnings`, `cargo test -p <touched_crate> -j 1` (or narrowest applicable target).
  Expected: all exit 0.

- [ ] **Step 5: Re-run jscpd on touched test path**
  Run: `npx -y jscpd@5.4.4 <touched-test-path> --reporters console`
  Expected: measurable clone reduction.

- [ ] **Step 6: Commit**
  Run: `git add <touched test files>; git commit -m "test: dedupe repeated rust test scaffolding"`

### Task 5: Desktop TUI color-support duplication (medium, clear local ownership)

**Files:**
- Modify: `crates/plugins/desktop/phoenix-tui-render/src/support/color.rs`
- Modify: `crates/plugins/desktop/phoenix-tui/src/terminal_workspace/color_support.rs`
- Modify/Create: small shared module in the already-correct owner crate (confirm whether `phoenix-tui-render` or a shared desktop support crate is canonical)
- Test: touched `phoenix-tui-render` / `phoenix-tui` unit tests

**Interfaces:**
- Consumes: existing color-support functions/types used by both modules
- Produces: one canonical color-support implementation + thin adapters/re-exports if needed

- [ ] **Step 1: Map callers and ownership**
  Run: `rg -n "color_support|support::color" crates/plugins/desktop/phoenix-tui crates/plugins/desktop/phoenix-tui-render`
  Expected: known call sites and canonical owner selected.

- [ ] **Step 2: Add/confirm unit tests around current behavior**
  Run: `cargo test -p phoenix-tui-render -j 1` and `cargo test -p phoenix-tui -j 1` (or targeted filters).
  Expected: baseline PASS.

- [ ] **Step 3: Extract shared implementation**
  Move duplicate logic to owner; keep public/internal signatures stable where possible.
  Expected: one implementation, no behavior change.

- [ ] **Step 4: Verify both crates**
  Run: `cargo fmt --all -- --check`; `cargo clippy -p phoenix-tui-render -p phoenix-tui --all-targets -j 1 -- -D warnings`; `cargo test -p phoenix-tui-render -p phoenix-tui -j 1`.
  Expected: exit 0.

- [ ] **Step 5: jscpd spot check**
  Run: `npx -y jscpd@5.4.4 crates/plugins/desktop/phoenix-tui-render crates/plugins/desktop/phoenix-tui --reporters console`
  Expected: reported color-support clone pair removed.

- [ ] **Step 6: Commit**
  Run: `git add <touched files>; git commit -m "refactor(desktop): dedupe tui color support"`

### Task 6: AI provider adapter mapping duplication (medium)

**Files:**
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/providers/azure_openai_responses.rs`
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/providers/openai_responses.rs`
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/providers/google.rs`
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/providers/google_vertex.rs`
- Modify: selected shared helper module in `crates/plugins/agents/phoenix-ai-providers/src/providers/` (or existing shared module)
- Test: provider tests under `crates/plugins/agents/phoenix-ai-providers/`

**Interfaces:**
- Consumes: existing provider request/response/stream types and provider-specific config
- Produces: shared internal mapping helpers for truly identical logic; provider-specific differences remain explicit

- [ ] **Step 1: Identify identical vs provider-specific blocks**
  Run: inspect the reported ranges and diff them manually (`git diff --no-index` not needed; use file reads/rg).
  Expected: a list of safe-to-share helpers (serialization/mapping/error translation) and blocks that must remain separate.

- [ ] **Step 2: Baseline provider tests**
  Run: `cargo test -p phoenix-ai-providers -j 1` (or targeted provider tests first, then full crate).
  Expected: PASS baseline.

- [ ] **Step 3: Extract one helper at a time**
  Start with the highest-confidence duplicate (azure/openai_responses or google/google_vertex). Keep function signatures private/internal.
  Expected: no API behavior change.

- [ ] **Step 4: Verify after each helper**
  Run: `cargo clippy -p phoenix-ai-providers --all-targets -j 1 -- -D warnings`; `cargo test -p phoenix-ai-providers -j 1`.
  Expected: exit 0 after each extraction.

- [ ] **Step 5: jscpd spot check**
  Run: `npx -y jscpd@5.4.4 crates/plugins/agents/phoenix-ai-providers/src/providers --reporters console`
  Expected: targeted clone pairs reduced; remaining duplicates justified.

- [ ] **Step 6: Commit**
  Run: `git add crates/plugins/agents/phoenix-ai-providers/...; git commit -m "refactor(models): dedupe provider adapter mapping"`

### Task 7: agent-ai / ai-providers stream duplication (medium-hard, ownership-sensitive)

**Files:**
- Modify: `crates/plugins/agents/phoenix-agent-ai/src/stream.rs`
- Modify: `crates/plugins/agents/phoenix-ai-providers/src/stream.rs`
- Possibly modify: owning crate `Cargo.toml`/module exports only if needed and boundary-correct
- Test: `phoenix-agent-ai` and `phoenix-ai-providers` tests

**Interfaces:**
- Consumes: existing stream event types / provider stream inputs
- Produces: one canonical stream-handling implementation in the correct owner; other crate delegates

- [ ] **Step 1: Confirm canonical owner**
  Run: `rg -n "stream" crates/plugins/agents/phoenix-agent-ai/src crates/plugins/agents/phoenix-ai-providers/src`; inspect crate dependencies and AGENTS plugin boundary rules.
  Expected: explicit owner decision written in commit/PR notes; no cycle.

- [ ] **Step 2: Baseline tests for both crates**
  Run: `cargo test -p phoenix-agent-ai -j 1`; `cargo test -p phoenix-ai-providers -j 1`.
  Expected: PASS baselines.

- [ ] **Step 3: Extract/delegate minimal shared stream path**
  Move only the duplicated logic proven identical; keep provider/agent-specific behavior local.
  Expected: one source of truth for shared stream transformation.

- [ ] **Step 4: Verify both crates + dependents as needed**
  Run: `cargo clippy -p phoenix-agent-ai -p phoenix-ai-providers --all-targets -j 1 -- -D warnings`; tests for both crates.
  Expected: exit 0.

- [ ] **Step 5: jscpd spot check**
  Run: `npx -y jscpd@5.4.4 crates/plugins/agents/phoenix-agent-ai/src/stream.rs crates/plugins/agents/phoenix-ai-providers/src/stream.rs --reporters console`
  Expected: major stream clone clusters removed.

- [ ] **Step 6: Commit**
  Run: `git add <touched files>; git commit -m "refactor(agents): unify shared ai stream handling"`

### Task 8: API host/parity handler duplication (harder, boundary-heavy)

**Files:**
- Modify: `crates/hosts/phoenix-api-parity-peer-ext/src/peer_discovery.rs`
- Modify: `crates/hosts/phoenix-api-parity-peer/src/peer/peer_discovery_support.rs`
- Modify: `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- Modify: `crates/hosts/phoenix-api-parity-rest/src/projects.rs`
- Modify: `crates/hosts/phoenix-api-kernel/src/lib.rs`
- Modify: `crates/hosts/phoenix-api-parity-completion/src/lib.rs`
- Test: corresponding `crates/hosts/*` tests / integration tests

**Interfaces:**
- Consumes: existing host route/service contracts
- Produces: shared internal helpers in the correct host-shared module/crate (only if already aligned with architecture)

- [ ] **Step 1: Map route/handler ownership and callers**
  Run: `rg -n "fn |router|route" <touched files>` and inspect module exports.
  Expected: confirm whether duplication is within same host crate (safe local extract) or cross-host (needs shared owner decision).

- [ ] **Step 2: Baseline targeted host tests**
  Run: targeted `cargo test -p <host-crate> -j 1` for each touched host crate.
  Expected: PASS baselines.

- [ ] **Step 3: Extract only within safe ownership boundary**
  Prefer local helper functions/modules inside same crate first; avoid new cross-host "utils" crates unless architecture already has one.
  Expected: no route/response shape change.

- [ ] **Step 4: Verify per crate**
  Run: clippy + tests for each touched host crate (`-j 1`, serialized).
  Expected: exit 0.

- [ ] **Step 5: jscpd spot check on touched host paths**
  Run: `npx -y jscpd@5.4.4 crates/hosts/phoenix-api-parity-peer-ext crates/hosts/phoenix-api-parity-peer crates/hosts/phoenix-api-parity-rest crates/hosts/phoenix-api-kernel crates/hosts/phoenix-api-parity-completion --reporters console`
  Expected: selected pairs reduced.

- [ ] **Step 6: Commit in small slices**
  Run: one commit per host family, e.g. `refactor(api): dedupe parity peer discovery helpers`.

### Task 9: Cross-layer contracts/kernel/platform duplication (hardest, highest risk)

**Files:**
- Modify: `crates/contracts/phoenix-agent-types/src/ai/mod.rs`
- Modify: `crates/contracts/phoenix-provider-contracts/src/events.rs`
- Modify: `crates/kernel/phoenix-core/src/ids.rs`
- Modify: `crates/platform/security/phoenix-security/src/identity/principal.rs`
- Modify: `crates/platform/storage/phoenix-storage-facade/src/lib.rs`
- Modify: `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs`
- Test: touched contract/kernel/platform/storage crates and downstream dependents as needed

**Interfaces:**
- Consumes: existing public contracts/types/IDs/storage facade APIs
- Produces: canonical type/ID/helper ownership; compatibility-preserving re-exports/type aliases only if required

- [ ] **Step 1: Ownership decision (must be explicit)**
  For each pair, document which crate owns the concept (contract vs kernel vs platform). Do not merge by convenience.
  Expected: written decision per pair before code moves.

- [ ] **Step 2: Baseline tests for touched crates**
  Run: targeted `cargo test -p phoenix-agent-types -p phoenix-provider-contracts -j 1` (serialized separately), then kernel/platform/storage crates as touched.
  Expected: PASS baselines.

- [ ] **Step 3: Minimal compatibility-preserving dedupe**
  Prefer re-exporting canonical type or extracting a small shared module in the already-canonical crate. Avoid breaking public signatures.
  Expected: no wire/schema/API break.

- [ ] **Step 4: Verify dependents**
  Run: `cargo clippy`/`cargo test` for touched crates and direct dependents (`-j 1`, serialized). For storage changes, use isolated external SurrealDB test path per AGENTS.
  Expected: exit 0; no boundary violations.

- [ ] **Step 5: jscpd spot check**
  Run: jscpd on touched crate pairs.
  Expected: clone reduced or intentionally accepted with rationale.

- [ ] **Step 6: Commit per pair**
  Run: separate commits (`refactor(contracts): ...`, `refactor(storage): ...`) to keep rollback easy.

### Task 10: Desktop native OS duplication (hard, platform-specific)

**Files:**
- Modify: `crates/plugins/desktop/phoenix-desktop-native/src/linux/held.rs`
- Modify: `crates/plugins/desktop/phoenix-desktop-native/src/windows/input.rs`
- Create/Modify: shared internal module under `crates/plugins/desktop/phoenix-desktop-native/src/` (OS-neutral only)
- Test: desktop-native tests for touched platforms/mocked logic

**Interfaces:**
- Consumes: OS-specific input/held state types
- Produces: small OS-neutral helper(s) for identical logic only; OS-specific entrypoints remain

- [ ] **Step 1: Prove semantic equivalence**
  Compare the two code paths line-by-line; identify only logic that is truly identical across OS.
  Expected: explicit keep-separate list (syscalls/OS types/timing differences).

- [ ] **Step 2: Baseline tests**
  Run: `cargo test -p phoenix-desktop-native -j 1` (and platform-specific checks available on host).
  Expected: PASS baseline.

- [ ] **Step 3: Extract OS-neutral helper only**
  Keep OS adapters thin; do not introduce `unsafe`/cfg hacks to force unification.
  Expected: reduced duplication without cross-OS behavior drift.

- [ ] **Step 4: Verify**
  Run: `cargo fmt --all -- --check`; `cargo clippy -p phoenix-desktop-native --all-targets -j 1 -- -D warnings`; `cargo test -p phoenix-desktop-native -j 1`.
  Expected: exit 0.

- [ ] **Step 5: jscpd spot check**
  Run: `npx -y jscpd@5.4.4 crates/plugins/desktop/phoenix-desktop-native/src --reporters console`
  Expected: targeted pair reduced.

- [ ] **Step 6: Commit**
  Run: `git add <touched files>; git commit -m "refactor(desktop): share os-neutral held-input logic"`

---

## Final Verification (after each batch / before push)

- [ ] **Run full jscpd rescan** (same excludes) and record before/after totals.
  Run: Task 1 scan command.
  Expected: clone count/dup% down; no accidental new hotspots.

- [ ] **Run required Phoenix gates for touched scope** (minimum) and pre-push gate before any push.
  Run (examples, scoped): `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -j 1 -- -D warnings` (or narrower during iteration, but full gate before push per AGENTS); touched tests; `powershell -ExecutionPolicy Bypass -File scripts/qa/pre-push-gate.mjs` only via the repo’s documented pre-push flow / `git push` hook path as applicable.
  Expected: exit 0.

- [ ] **Safety check**
  Run: `git status --short`; `git diff --stat`
  Expected: only intended files; no secrets/operator files/scratch.

## Suggested Execution Order (easy -> hard)

1. Task 1 (baseline/excludes) — no behavior risk.
2. Task 2 (noise filtering) — reporting only.
3. Task 3 (frontend test dedupe) — low risk.
4. Task 4 (Rust test dedupe) — low/medium risk.
5. Task 5 (TUI color support) — medium, local.
6. Task 6 (provider adapter mapping) — medium.
7. Task 7 (agent-ai/ai-providers stream) — medium/hard, ownership decision.
8. Task 8 (host/parity API helpers) — hard, many call sites.
9. Task 10 (desktop native OS-neutral extraction) — hard, platform semantics.
10. Task 9 (cross-layer contracts/kernel/platform/storage) — hardest, highest architectural risk.

## Notes on "100% safe"

No refactor can be guaranteed risk-free, but this plan is designed for maximum safety: behavior-preserving changes only, one small family at a time, owner-first decisions, baseline tests before edits, clippy/tests after each slice, and jscpd rescans to prove reduction. Any duplicate that is intentional, generated, or ownership-unclear is marked "defer/accept with rationale" instead of forced dedupe.
