# Phoenix Duplication Cleanup & Canonicalization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove/resolve all confirmed project duplications and overlap risks (config, routes, orphan/dead surfaces, overlapping domain ownership, naming drift) without adding features, while preserving behavior through proof, redirection, and strict verification.

**Architecture:** Use a safety-first “inventory → prove ownership → canonicalize → redirect/link → delete dead copy → verify” loop. No new product behavior. For every duplicate: identify canonical owner, migrate callers to canonical path, keep compatibility re-exports/route mounts only where required, then remove unused duplicate. Treat route collisions and domain overlaps as behavior-risk until mount/owner proof exists.

**Tech Stack:** Rust workspace (Cargo, rustc/clippy/rustdoc), PowerShell, Node (read-only analysis scripts), Axum route composition in `crates/hosts/*`, Phoenix plugin/host boundaries, Bun/TypeScript frontend (`frontend/`).

**Spec:** User request (2026-12-26): “analyis this full project full find all the kind of available duplications” + “write an well advanced version of plan…” (no new features; full working; remove duplication; reusable; proper cleanup/redirection/linking; 100% safe/optimized). Evidence baseline: static analysis performed in-session (see “Evidence Baseline”).

## Global Constraints

- Follow `AGENTS.md` (repo root) strictly; preserve unrelated local edits; do not touch live operator data/stores.
- No new features. No behavior changes except removing proven-dead duplicates and adding safe canonical redirections/links required to preserve existing behavior.
- No embedded SurrealDB engine/features (`kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://`/file datastore). DB tests only against isolated external SurrealDB via `powershell/tests/Run-IsolatedDbTests.ps1`.
- Phoenix architecture: backend feature logic stays in plugins/owning crates; hosts compose/route only. No host feature-logic expansion, no parallel registries.
- No lint suppression, no `unsafe` shortcuts, no weakened tests/gates, no `#[ignore]`/skips to pass. Fix root causes.
- One Cargo command at a time; use short space-free `CARGO_TARGET_DIR` (`$env:PHOENIX_TARGET_DIR` / `C:\phx-t` on this host) and `-j 1`. Deny warnings (`$env:CARGO_BUILD_WARNINGS='deny'`).
- Config is canonical/typed (`phoenix-config` / existing config system). Do not add hardcoded env-specific values or duplicate settings.
- Every deletion requires proof of non-use (workspace/reference/mount/consumer check) + passing affected gates. Prefer deprecation/re-export/redirect before removal when externally reachable.
- Keep evidence: exact commands, exit codes, test counts, affected targets/features.

## Evidence Baseline (static, 2026-12-26)

- Workspace member duplicates in `Cargo.toml`: `crates/hosts/phoenix-api` x2, `crates/hosts/phoenix-api-kernel` x2, `crates/hosts/phoenix-cli` x2, `crates/verification` x2 (172 entries / 168 unique).
- Stale excluded duplicate reference: `Cargo.toml` excludes non-existent `crates/hosts/phoenix-api-parity` (“in-progress duplicate…”). Active `phoenix-api-parity-*` crates exist as extracted route families.
- Route path-definition collisions (15): `/api/live`, `/health`, `/api/memory`, `/api/agents`, `/api/skills/tiers/quarantine`, `/api/groups/by-project/{project_id}`, `/api/apex/sessions/{session_id}`, `/api/companies/{slug}`, `/api/bots/{bot_id}/state`, `/api/recipes/{name}`, `/api/arena/runs`, `/api/goals/contracts`, `/api/mcp/config`, `/api/harness/runs`, `/api/harness/runs/{run_id}` (see Task 2).
- Orphan/excluded crate: `crates/plugins/scheduling/phoenix-workflow` (workspace exclude, “orphan crate…” PA-08).
- Overlap domains needing owner proof: desktop control (`phoenix-computer`, `phoenix-computer-use`, `phoenix-desktop-control`, desktop-native/hud), terminal UI (`phoenix-tui` vs `phoenix-agent-terminal-ui`), goals (`phoenix-goals-core` vs `phoenix-goal-engine`), memory/cognition fragmented crates, company/workspace naming scope.
- Frontend duplicate filenames (content not identical): `shared.tsx` (3), `agents.ts` (2), `bots.ts` (2), `inbox.ts` (2), `StatusDot.tsx` (2), `BotDetailPanel.tsx` (2).
- No identical source-content duplicates by SHA-256 across scanned `*.rs,*.ts,*.tsx,*.toml,*.md` in crates/frontend/apps/docs.

## Review Focus

- A route path “duplicate” that is actually intentionally mounted in separate routers/namespaces gets deleted/merged incorrectly — preserve externally visible behavior by proving mount graph and running route/API checks before removal. (Pinned: Task 3 mount map + Task 4/5 per-collision contract tests before move; Task 10 re-scan.)
- Removing an “orphan/unused” crate or workspace member that is referenced by scripts/docs/generated tooling/feature wiring breaks CI or local workflows — prove zero real consumers with `rg` + workspace/manifest/script checks before delete. (Pinned: Task 1 ledger proof, Task 2 metadata check, Task 6 reference scan + metadata.)
- Consolidation breaks plugin boundary (host gains feature logic, or a parallel registry/adapter appears) — keep composition in hosts, behavior in owning plugin/service crate. (Pinned: Task 3 owner rule + Task 7/8 ownership matrix/dependency-direction checks.)
- Cleanup accidentally changes runtime config/defaults or duplicates config sources — keep one canonical typed config source and verify defaults/serialization tests. (Pinned: Task 2 metadata/default-config tests as applicable; Task 10 full affected gates.)
- “Cleanup” weakens safety/quality gates (suppressed lint, removed test, skipped DB isolation) — verify gates with exact commands and nonzero test counts. (Pinned: Global Constraints + Task 10 exact command/exit-count evidence.)

---

## Phase 0 — Safety Baseline & Inventory (no behavior changes)

### Task 1: Capture baseline and build the duplication ledger

**Files:**
- Create: `docs/superpowers/plans/2026-12-26-duplication-cleanup-ledger.md`
- Read: `Cargo.toml`, `crates/hosts/phoenix-api/src/lib.rs`, `crates/hosts/phoenix-api/src/frontend.rs`, `crates/hosts/phoenix-host-composition/src/lib.rs`

**Interfaces:**
- Produces: a ledger table with columns `id, kind, paths, canonical_owner, consumers, proof, redirect_strategy, delete_criteria, status` for every finding in Evidence Baseline + any new confirmed duplicate found.

- [ ] **Step 1: Record baseline (read-only)**
  Run: `git status --short; git branch --show-current; git rev-parse HEAD`
  Expected: outputs recorded in ledger header (no edits).

- [ ] **Step 2: Re-run static duplication inventory (read-only)**
  Run:
  - `node -e "...hash scan..."` (same method as analysis; exclude `target/`, `node_modules/`, `.git/`)
  - `rg -n --glob '*.rs' '\.route\("' crates/hosts` and group by path
  - workspace member duplicate check on `Cargo.toml`
  Expected: confirm Evidence Baseline; capture any drift as new ledger rows.

- [ ] **Step 3: Create ledger with one row per duplication**
  Include all Evidence Baseline items and mark each `status=todo` with an owner hypothesis and proof command.
  Expected: ledger exists; every known duplication has an ID (DUP-001...).

- [ ] **Step 4: Verify no accidental edits**
  Run: `git status --short`
  Expected: only the new plan/ledger docs (if created) appear.

- [ ] **Step 5: Commit (only if user authorizes commits)**
  `git add docs/superpowers/plans/2026-12-26-duplication-cleanup.md docs/superpowers/plans/2026-12-26-duplication-cleanup-ledger.md && git commit -m "docs: add duplication cleanup plan and ledger"`

## Phase 1 — Manifest/Config Canonicalization (low risk)

### Task 2: Remove duplicate workspace members and stale parity exclusion commen

**Files:**
- Modify: `Cargo.toml`
- Test/read: workspace metadata outpu

**Interfaces:**
- Consumes: Task 1 ledger IDs for manifest duplicates.
- Produces: single canonical workspace member entries; accurate exclusion comment.

- [ ] **Step 1: Write/record a failing-proof check (pre-fix)**
  Run workspace-member duplicate check (Task 1 script/command) and capture output showing the 4 duplicates.
  Expected: duplicates present.

- [ ] **Step 2: Edit `Cargo.toml` minimally**
  - Remove duplicate member entries so each path appears once: `crates/hosts/phoenix-api`, `crates/hosts/phoenix-api-kernel`, `crates/hosts/phoenix-cli`, `crates/verification`.
  - Update stale comment that references non-existent `crates/hosts/phoenix-api-parity` to reflect current reality (parity route families extracted as `phoenix-api-parity-*`; no monolith dir). Do not delete historical meaning; make it accurate.
  - Do not reorder unrelated members.

- [ ] **Step 3: Re-run duplicate-member check**
  Run same command.
  Expected: `TOTAL_MEMBER_ENTRIES == UNIQUE` (no duplicates).

- [ ] **Step 4: Verify workspace metadata resolves**
  Run: `$env:CARGO_BUILD_WARNINGS='deny'; cargo metadata --no-deps --format-version 1 -j 1` (with approved short `CARGO_TARGET_DIR`).
  Expected: exit code 0.

- [ ] **Step 5: Commit (authorized only)**
  `git add Cargo.toml && git commit -m "chore: dedupe workspace members and fix stale parity note"`

## Phase 2 — Route Duplication Canonicalization (highest risk, proof-driven)

### Task 3: Build API route mount/ownership map

**Files:**
- Create: `docs/superpowers/plans/2026-12-26-route-ownership-map.md`
- Read: `crates/hosts/phoenix-api/src/lib.rs`, `crates/hosts/phoenix-api/src/routes/**`, `crates/hosts/phoenix-api-*/src/**`, `crates/hosts/phoenix-host-composition/src/**`

**Interfaces:**
- Produces: for every colliding path, record: defining files, handler names, HTTP methods, router builder function, where mounted (`merge`/`nest`/`route` chain), runtime exposure, canonical owner decision, compatibility action.

- [ ] **Step 1: Map mount graph from code**
  Run/read: `rg -n "merge\(|nest\(|route\(|Router::new" crates/hosts/phoenix-api/src/lib.rs crates/hosts/phoenix-host-composition/src crates/hosts/phoenix-api-*/src`
  Expected: each route family’s mount point identified.

- [ ] **Step 2: Classify each of the 15 collisions**
  Mark each as one of: `true-duplicate-handler`, `same-path-different-method-split`, `dead/unmounted-duplicate`, `intentional-multi-mount-compat`, `stale-test-only`.
  Expected: no “unknown” without a concrete blocker.

- [ ] **Step 3: Define canonical owner per collision**
  Rules: keep existing externally used path; owner is the domain crate already responsible (e.g. cognitive owns memory, evolution owns skills/recipes, company-* owns company routes). `phoenix-api` keeps only composition/wiring.
  Expected: owner + redirect strategy recorded.

- [ ] **Step 4: Commit doc (authorized only)**

### Task 4: Deduplicate identical/same-crate route definitions (safe local)

**Files:**
- Modify: `crates/hosts/phoenix-api/src/frontend.rs` (duplicate `/api/live` registration in same file)
- Modify if needed: same-crate split duplicates only after proof (`companies.rs/company.rs`, `company_workforce.rs/workforce.rs`)
- Test: existing tests in touched crates/files

**Interfaces:**
- Consumes: Task 3 ownership map.
- Produces: one canonical route registration per path within a crate/router; shared handler function reused.

- [ ] **Step 1: Add/identify failing or protective test**
  For `frontend.rs` `/api/live` duplicate, locate existing frontend/router test or add a small focused test asserting `/api/live` responds as before from the composed router.
  Run: targeted `cargo test -p phoenix-api <test_name> -j 1` (short target dir).
  Expected: pass before change (baseline) or failing test only if you are codifying missing coverage.

- [ ] **Step 2: Remove duplicate registration, keep one canonical route**
  In `frontend.rs`, keep one `.route("/api/live", ...)` and route tests/helpers through it. No behavior change.

- [ ] **Step 3: For same-crate splits (`/api/companies/{slug}`, `/api/bots/{bot_id}/state`)**
  If methods differ but split causes maintenance duplication, consolidate into one router builder with explicit `.route(..., get(...).delete(...))` / method routing while preserving handlers and paths. If split is intentional and clear, record “no-op, not duplicate behavior” in ledger.

- [ ] **Step 4: Run targeted tests**
  Run: `cargo test -p phoenix-api -j 1` (or narrowed tests first, then package tests as needed), `cargo test -p phoenix-api-company-core -j 1`, `cargo test -p phoenix-api-company-workforce -j 1` (only packages touched).
  Expected: PASS with nonzero test counts.

- [ ] **Step 5: Commit (authorized only)**

### Task 5: Deduplicate cross-crate route collisions by canonical owner + re-export/link

**Files:**
- Modify (as map dictates): `crates/hosts/phoenix-api/src/lib.rs`, `crates/hosts/phoenix-api/src/routes/parity/tail.rs`, `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`, `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`, `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`, `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs`, `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`, `crates/hosts/phoenix-api-company-apex/src/apex.rs`, `crates/hosts/phoenix-api-parity-rest/src/*`, `crates/hosts/phoenix-api-parity-ext/src/*`, `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs`
- Test: affected crate tests + API integration tests covering those endpoints

**Interfaces:**
- Consumes: Task 3 route ownership map.
- Produces: one canonical handler/router per behavior; other locations either removed (if dead/unmounted) or delegating via shared router function/import (no copied handler logic).

- [ ] **Step 1: For each collision, write/locate a regression/contract test before moving**
  Cover path+method+status shape for: `/api/memory`, `/api/agents`, `/api/skills/tiers/quarantine`, `/api/recipes/{name}`, `/api/groups/by-project/{project_id}`, `/api/harness/runs*`, `/api/arena/runs`, `/api/goals/contracts`, `/api/mcp/config`, `/api/apex/sessions/{session_id}`, `/health`, `/api/live`.
  Run targeted crate tests first.
  Expected: existing behavior locked.

- [ ] **Step 2: Apply canonicalization pattern**
  Per collision:
  - If duplicate handler logic exists: move/keep logic in canonical owner, expose `pub fn router(...) -> Router<...>` / handler constructor; replace duplicate with call/import.
  - If both routers are mounted intentionally: mount one shared router function (single source) rather than two definitions.
  - If one is dead/unmounted: delete it after proving no mount/reference.
  - Keep route paths stable.

- [ ] **Step 3: Remove dead duplicate code after proof**
  Use `rg -n "<handler_name>|<route_path>" crates/hosts` before deletion.
  Expected: no remaining duplicate definition; references point to canonical owner.

- [ ] **Step 4: Run affected crate tests/gates**
  Run (one command at a time, short target dir): `cargo check -p phoenix-api -j 1` plus touched `phoenix-api-*` crates; then targeted `cargo test -p <crate> -j 1` for each touched crate.
  Expected: PASS, zero warnings under deny-warnings.

- [ ] **Step 5: Update route ownership map/ledger statuses**
  Mark each collision `resolved` with proof.

- [ ] **Step 6: Commit (authorized only)**

## Phase 3 — Orphan/Dead Code Cleanup (proof-driven)

### Task 6: Resolve `phoenix-workflow` orphan duplicate/residue

**Files:**
- Modify: `Cargo.toml` (workspace exclude comment/list) only if decision changes
- Possibly remove: `crates/plugins/scheduling/phoenix-workflow/` (only if proven unused/dead)
- Read: all references `rg -n "phoenix-workflow|phoenix_workflow" .`

**Interfaces:**
- Produces: either (A) crate deleted with proof and no references, or (B) crate retained but clearly marked as reference-only with no build confusion; ledger updated.

- [ ] **Step 1: Prove reference status**
  Run: `rg -n "phoenix-workflow|phoenix_workflow" Cargo.toml crates scripts docs .github frontend`
  Expected: know every reference.

- [ ] **Step 2: Choose safe action**
  - If no real consumer/build/script reference: remove crate dir and remove stale exclude entry/comment OR keep exclude but remove dead dir only with explicit proof. Prefer deleting truly dead code.
  - If references exist (docs/scripts): update references to canonical workflow mechanism (`phoenix-recipes`/scheduler/orchestrator as appropriate) or mark historical.

- [ ] **Step 3: Verify no workspace breakage**
  Run: `cargo metadata --no-deps --format-version 1 -j 1`
  Expected: exit 0.

- [ ] **Step 4: Commit (authorized only)**

## Phase 4 — Domain Overlap Canonicalization (no feature changes)

### Task 7: Desktop control domain boundary map and dedupe

**Files:**
- Create/update: ledger section for desktop domain
- Read/modify only if needed: `crates/plugins/tools/phoenix-computer/*`, `crates/plugins/tools/phoenix-computer-use/*`, `crates/plugins/desktop/phoenix-desktop-control/*`, `crates/plugins/desktop/phoenix-desktop-native/*`, `crates/plugins/desktop/phoenix-desktop-hud/*`, `crates/hosts/phoenix-api-execution/src/execution/operator.rs`

**Interfaces:**
- Produces: explicit ownership matrix (OS automation primitive / external driver observe-act / session+policy gate / HUD/native surface). No duplicate implementations of same responsibility.

- [ ] **Step 1: Map responsibilities and call graph**
  Run: `rg -n "computer|desktop_control|computer_use|desktop_native|hud" crates/hosts crates/plugins/tools crates/plugins/desktop`
  Expected: owner and consumers identified.

- [ ] **Step 2: Remove true duplicates only**
  If two crates implement same function/flow, keep canonical one and convert other to thin re-export/adapter over canonical trait/API. Do not merge unrelated crates.

- [ ] **Step 3: Add/adjust boundary tests**
  Existing tests in touched crates must pass; add focused test only where dedupe removed an ambiguity.
  Run targeted package tests.

- [ ] **Step 4: Verify affected crates**
  `cargo check -p <touched> -j 1` and `cargo test -p <touched> -j 1`.

### Task 8: Terminal UI / goals / memory ownership cleanup

**Files:**
- Modify docs/ledger + only proven-duplicate code locations.
- Candidate areas: `crates/plugins/desktop/phoenix-tui/*`, `crates/plugins/desktop/phoenix-agent-terminal-ui/*`, `crates/plugins/goals/phoenix-goals-core/*`, `crates/plugins/delegation/phoenix-goal-engine/*`, memory crates under `crates/plugins/memory/*`.

**Interfaces:**
- Produces: canonical ownership notes + removal of dead duplicate code/re-exports where proven.

- [ ] **Step 1: Prove whether overlap is layered or duplicate**
  For each domain, capture dependency direction and symbol usage (`rg` for duplicate type/function names; Cargo deps).
  Expected: classify `layered` vs `duplicate`.

- [ ] **Step 2: Canonicalize duplicates only**
  - TUI: keep `phoenix-tui` as shared UI library; `phoenix-agent-terminal-ui` remains app layer. Remove copied logic only if identical logic exists in both and can be imported.
  - Goals: keep `phoenix-goals-core` as canonical service contract/owner; `phoenix-goal-engine` consumes it (no parallel contract/store logic).
  - Memory: do not big-bang merge; only remove proven-dead duplicate modules/types and route consumers to existing canonical owner.

- [ ] **Step 3: Targeted tests/checks for touched crates**
  Run package-scoped checks/tests.

- [ ] **Step 4: Ledger update with proof**

## Phase 5 — Frontend naming/drift cleanup (no UX change)

### Task 9: Resolve duplicate frontend filenames safely

**Files:**
- Modify/import-update only as needed: `frontend/src/**/shared.tsx`, `frontend/src/features/agents/agents.ts`, `frontend/src/features/teams/agents.ts`, `frontend/src/features/workspace/bots.ts`, `frontend/src/features/workforce/bots.ts`, `frontend/src/features/inbox/inbox.ts`, `frontend/src/features/companies/inbox.ts`, `frontend/src/features/assistant/StatusDot.tsx`, `frontend/src/features/teams/StatusDot.tsx`, `frontend/src/features/workspace/BotDetailPanel.tsx`, `frontend/src/features/workforce/BotDetailPanel.tsx`

**Interfaces:**
- Produces: no ambiguous duplicate-named modules for different purposes; imports point to canonical module names/paths.

- [ ] **Step 1: Prove each duplicate is not content-identical and map imports**
  Run `rg -n "from .*StatusDot|BotDetailPanel|/agents|/bots|/inbox|shared"` in `frontend/src`.
  Expected: consumers known.

- [ ] **Step 2: Rename/disambiguate only where confusing**
  Keep behavior identical. Prefer descriptive names (e.g. `TeamsStatusDot.tsx`) or consolidate to one shared component when props/behavior are actually identical (prove by diff + tests).
  Do not consolidate if behavior differs.

- [ ] **Step 3: Run frontend checks (if frontend touched)**
  Inspect `frontend/package.json` for scripts; run applicable typecheck/unit tests (Bun) in `frontend/`.
  Expected: pass.

- [ ] **Step 4: Commit (authorized only)**

## Phase 6 — Final Verification & Handoff

### Task 10: Full affected verification and evidence

**Files:**
- Modify: `docs/superpowers/plans/2026-12-26-duplication-cleanup-ledger.md` (final statuses/evidence)

**Interfaces:**
- Produces: evidence-backed completion report; no unresolved “unknown” duplicates.

- [ ] **Step 1: Rust strict gates for touched scope (minimum)**
  With `$env:CARGO_BUILD_WARNINGS='deny'` and short `CARGO_TARGET_DIR`, one command at a time, `-j 1`:
  - `cargo check --workspace --all-targets --locked -j 1` (if scope/risk warrants)
  - `cargo clippy --workspace --all-targets -j 1 -- -D warnings` (if scope/risk warrants)
  - touched crate/package tests (`cargo test -p <crate> -j 1`) with nonzero counts recorded
  - `$env:RUSTDOCFLAGS='-D warnings'; cargo doc --workspace --no-deps --locked -j 1` when public/API surface changed
  - `cargo check -p phoenix-cli --no-default-features --locked -j 1` when CLI/workspace graph touched
  Expected: all exit 0; warnings denied.

- [ ] **Step 2: Frontend gates (if touched)**
  Run package.json-declared checks (typecheck/tests/build as applicable).
  Expected: exit 0.

- [ ] **Step 3: Duplication re-scan**
  Re-run Task 1 inventory commands.
  Expected: workspace member duplicates = 0; stale parity-monolith reference resolved; 15 route collisions resolved or explicitly justified as intentional shared mount with single canonical handler; orphan decision implemented; ledger has no todo for confirmed duplicates.

- [ ] **Step 4: Handoff/report**
  Report: expected vs observed, exact commands/exit codes/counts, changed files, remaining risks/blockers, and any NOT RUN items.

- [ ] **Step 5: Commit (authorized only)**

## Execution Notes (safety/optimization)

- **No big-bang refactor.** Land in small verified slices (manifest → route map → route dedupe → orphan → domain boundaries → frontend).
- **Redirection/linking pattern:** canonical owner exports router/function/type; duplicates become `pub use`/wrapper calls or are deleted when unmounted. Never copy logic into a second place.
- **Performance:** removing duplicate route handlers/registrations and dead crates reduces maintenance/build surface; avoid broad dependency churn. Measure only if a change claims perf impact (`PHOENIX_PERFORMANCE_BASELINE.md` rules apply).
- **Blocked case rule:** if a duplication cannot be proven safe to remove (unknown consumer/mount), mark BLOCKED in ledger with evidence and continue independent items. Never “cleanup” by guess.

---

## Verified Audit Addendum

This addendum records a read-only recheck of the current worktree at `156685dc5b2896dbc2ece8d7b04779237c5d2270`, including the existing local changes and untracked files. It supplements the evidence baseline above. Where counts differ, this addendum is the current measurement. The worker instructions and commit steps elsewhere in this document remain plan content. This addendum does not authorize code changes, commits, database operations, or external actions.

### Scan scope and method

- Scanned 4,189 first-party source files across Rust, TypeScript, JavaScript, PowerShell, shell, and SurrealQL. Vendored code, installed dependencies, build output, and vendored skill examples were excluded.
- Compared whole-file SHA-256 hashes and normalized code windows. Whole-file matches below are data, fixtures, configuration, or assets. No first-party source-code file was byte-identical to another source-code file.
- Rechecked function copies, route declarations, manifest entries, workspace members, frontend DTOs, and test-loader patterns against the current working tree.
- This was static analysis. It did not establish runtime route reachability and did not run Rust or frontend test gates.

### Confirmed code and behavior copies

| Priority | Duplication | Current evidence | Review classification |
|---|---|---|---|
| High | Provider credential encryption | `crates/hosts/phoenix-api-execution/src/parity_compat.rs:18` and `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs:111` contain the same encryption body. Decryption is already re-exported from `phoenix-security`. | Confirmed behavior copy. Security-sensitive semantics can drift. |
| High | Mention parsing and share-all policy | `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs:1381,1404`, `crates/plugins/work/phoenix-groupchat/src/bot_turns.rs:53,205`, and `crates/plugins/work/phoenix-messages/src/domain/share.rs:18,38`. The two helpers are exact copies across all three locations. | Confirmed business-rule copy across a host and two plugins. |
| High | Goal/task JSON serialization | `crates/hosts/phoenix-api/src/lib.rs:5654-5659` and `crates/hosts/phoenix-api-kernel/src/lib.rs:998-1005`. Both `goal_json` and `task_json` have matching bodies. | Confirmed serialization copy with live callers in both locations. |
| Medium | Parity ledger serialization | `crates/hosts/phoenix-api-parity-completion/src/lib.rs:90,102` and `crates/hosts/phoenix-api-kernel/src/lib.rs:1594,1606`. The `record_json` and `record_with_events_json` helpers match. Related load and transition helpers are also repeated. | Confirmed helper family copy. |
| Medium | Desktop state transition predicate | `crates/platform/storage/phoenix-storage-desktop-repos/src/repositories/desktop_repository.rs:259` and `crates/plugins/desktop/phoenix-desktop-control/src/support.rs:226`. | Confirmed policy copy across storage and plugin layers. |
| Medium | Provider adapter boilerplate | Identical `refresh_credentials` bodies occur in Anthropic, OpenAI, and OpenAI-compatible provider modules. `fetch_supported_model_info` also has identical bodies across provider modules. | Exact adapter-method copies. Review provider semantics before extracting a shared helper. |

### Contract, UI, and test duplication

- Frontend activity models overlap in `frontend/src/lib/group-activity.ts:58` and `frontend/src/lib/group-coordination-model.ts:31,74`. The `AgentActivity` shapes and state vocabularies need parity review.
- Project DTOs overlap in `frontend/src/lib/projects.ts` and `frontend/src/lib/project-inspector.ts`. The inspector's nullable `CollaborationSettings` fields are documented as intentional. Preserve that distinction unless callers and server payloads prove a common contract is safe.
- `VitalsSection.tsx` and `SystemMonitorSection.tsx` both load the same system-vitals family. `VitalsSection.tsx:59,70` defines local GiB/byte formatters while `frontend/src/lib/vitals-format.ts:40,58` already owns shared formatters.
- 130 of 392 `frontend/tests/unit/*.test.mjs` files contain a direct TypeScript transpilation call without importing `frontend/tests/support/test-modules.mjs`.
- A common mock-daemon protocol block appears across the terminal UI headless integration tests and the in-crate interactive test module. Shared fixture behavior is a candidate for centralization while scenario assertions remain local.

### Byte-identical non-source files

| Copies | Notes |
|---|---|
| `apps/downloader/resources/icon.ico` and `frontend/src-tauri/icons/icon.ico` | Same binary icon asset. |
| `crates/examples/plugins/composition/profile.toml` and `examples/plugins/composition/profile.toml` | Same example profile content. |
| `crates/kernel/phoenix-arch-tests/baselines/g18-concern-stores.json` and `crates/kernel/phoenix-arch-tests/baselines/g19-concern-vocabularies.json` | Both are the same empty baseline payload. |
| `crates/plugins/desktop/phoenix-agent-terminal-ui/tests/fixtures/ascii-wrap-golden.json` and `tests/integration/phoenix-agent-terminal-ui/fixtures/ascii-wrap-golden.json` | Same 57,968-byte golden fixture. |

These copies can be intentional. Their owners should document whether they are independent snapshots or consumers of one canonical asset.

### Manifest, package, and configuration duplication

- `Cargo.toml` has 160 workspace member entries and 159 unique paths. `crates/verification` is the only repeated member, at lines 74 and 101. The original four-member count is stale.
- `Cargo.lock` contains 153 package names with more than one resolved version and 192 additional version entries. Examples include `axum`, `tower`, `syn`, and `windows-sys`. This is dependency-graph multiplicity, not necessarily an avoidable direct dependency.
- Version mirrors are intentional configuration. Rust 1.100.1 is present in `config/versions.json` and `rust-toolchain.toml`. Bun 1.5.0 is present in `config/versions.json` and `frontend/package.json`. Existing checks cover those mirrors. The root Cargo `rust-version = 1.87` is an MSRV floor and has a different role.
- Four exact file pairs were found across the scanned project. No whole-file source-code clones were found.

### Current route-path classification

The route list in the original baseline counts reused path strings. The current generator sees method-aware registrations. Most listed paths are split by HTTP method, which can be an intentional REST resource surface.

| Path | Current source shape |
|---|---|
| `/api/live` | Production registration in `phoenix-api/src/lib.rs:443`. Two additional registrations are test router fixtures in `phoenix-api/src/frontend.rs:176,315`. |
| `/health` | One current exact path registration in `phoenix-api/src/lib.rs:441`. `/api/health` is a separate alias. |
| `/api/memory` | GET/POST in the monolithic API and DELETE in the extracted cognitive family. Different methods. |
| `/api/agents` | GET in the monolithic API and POST in parity REST. Different methods. |
| `/api/skills/tiers/quarantine` | GET in evolution and POST in the parity tail. Different methods. |
| `/api/groups/by-project/{project_id}` | GET in collaboration and POST in parity REST. Different methods. |
| `/api/apex/sessions/{session_id}` | GET in company-apex and DELETE in parity-ext. Different methods. |
| `/api/companies/{slug}` | GET and DELETE in separate modules of company-core. Different methods. |
| `/api/bots/{bot_id}/state` | GET and POST in separate modules of company-workforce. Different methods. |
| `/api/recipes/{name}` | GET in evolution and PUT in core unification. Different methods. |
| `/api/arena/runs` | GET in parity REST and POST in parity-ext. Different methods. |
| `/api/goals/contracts` | GET in parity REST and POST in parity-ext. Different methods. |
| `/api/mcp/config` | GET in parity REST and PUT/PATCH in parity-ext. Different methods. |
| `/api/harness/runs` | Production GET/POST registrations are in parity REST. Evolution and parity-rest also contain test probes for GET. |
| `/api/harness/runs/{run_id}` | Production GET is in parity REST. Evolution and parity-rest also contain test probes. |

`node scripts/endpoint-manifest.mjs --check` exited 1 because `qa/endpoint-manifest.json` is stale. The current source scan reports 1,618 method-path bindings, 1,607 distinct method-path pairs, 11 repeated entries across eight reported keys, and 12 unresolved entries. The duplicate report includes test probes and repeated source-site expansion, including model-config routes reported from the same source lines. Confirm the host mount graph before treating those entries as live collisions.

### Corrections and limits for the original plan

- Task 4 should describe `/api/live` as repeated test fixture setup plus one production route. It is not a repeated production registration in `frontend.rs`.
- Task 3 and Task 5 should map method and mount context for each route. Path-string reuse alone is insufficient evidence for removing or merging routes.
- Every frontend path listed under Task 9 with the `frontend/src/features/...` prefix is absent in this checkout. The duplicate basenames currently live under `frontend/src/components`, `frontend/src/lib`, and `frontend/src/types`.
- The `phoenix-api-parity` text in `Cargo.toml` is a stale comment. That path is not in the workspace exclude array. The `phoenix-workflow` path is actually excluded and has no direct workspace dependency, but scripts and documentation still reference it. Treat its removal as unproven until those references are classified.
- At the initial audit, the worktree contained 38 modified tracked files and five untracked files. Task 1's expectation that only the plan and ledger appear in `git status` could not be applied to that baseline.
- The plan itself repeats evidence through baseline, per-task, and final-rescan sections. That repetition is useful for a staged plan. A separate ledger should carry one evidence row per confirmed finding so route candidates, exact clones, fixtures, and dependency multiplicity are not conflated.

## Additional Findings From Deeper Pass

This read-only follow-up began at `156685dc5b2896dbc2ece8d7b04779237c5d2270`. During the audit, HEAD advanced to `a44e1e41fbfce16c6c0d01130ef56ea45493d756` with the previously modified tracked files and migration `0127_provider_key.surql`. I did not create that commit. The source content scanned here is represented by the new revision. A whole-file hash scan covered 5,612 tracked and nonignored untracked repository files. It again found only the four byte-identical non-source pairs listed above. Additional source-window and type-shape scans surfaced the findings below. Adjacent matching windows were consolidated by owner so overlapping windows do not inflate the count.

### Cross-crate contracts and state models

| Priority | Duplication | Evidence | Classification |
|---|---|---|---|
| High | Assistant-message event contract | `crates/contracts/phoenix-agent-types/src/ai/mod.rs:498,509,517,670` and `crates/contracts/phoenix-provider-contracts/src/events.rs:26,37,46,131` define parallel stop-reason enums and the same event vocabulary. The provider-contracts module header says this was ported from `phoenix-ai-types::event_stream` and that its source variants are reproduced exactly. Payload and serde types have some differences, including the `tool_calls` alias in the agent contract. | Documented contract mirror with drift risk. Check callers and wire compatibility before choosing an owner. |
| High | Assistant-message event stream machinery | `crates/plugins/agents/phoenix-ai-types/src/event_stream.rs:98-260` and `crates/contracts/phoenix-provider-contracts/src/events.rs:272-520` contain parallel shared queue, writer, stream, terminal-result and waiter logic. Both model writer counts, a queue, a waker, a resolved message and oneshot waiters. Poisoned-mutex handling differs between copies. | Behavior copy with a concrete divergence point. Consolidation would need contract and concurrency tests. |
| Medium | Proactive acceptance mode | `crates/plugins/proactive/phoenix-superagent-core/src/domain/policy.rs:42` and `crates/plugins/proactive/phoenix-superagent/src/policy.rs:13` define `AcceptMode` with the same three variants and serde naming. Manual conversions occur in `crates/plugins/proactive/phoenix-superagent/src/api/routes.rs:527-529` and `crates/plugins/proactive/phoenix-superagent/src/replay.rs:354-356`. | Same policy vocabulary represented twice inside the plugin family. |
| Medium | Desktop element contracts | `ObservedElement` has the same four fields in `crates/contracts/phoenix-desktop-types/src/accessibility.rs:10` and `crates/plugins/tools/phoenix-computer/src/computer.rs:5`. `ElementAction` has matching variants and payloads in `crates/plugins/tools/phoenix-computer/src/computer.rs:38` and `crates/plugins/desktop/phoenix-desktop-control/src/tools.rs:300`. | Contract mirror across desktop capabilities with separate local types. |
| High | Integrity ratchet result and implementation | `crates/verification/engine/lib.rs:356-380` and `crates/verification/harness/mod.rs:705,827-840` repeat the `IntegrityRatchetResult` and `CrateIntegrityData` shapes and expose separate `run_integrity_ratchet` functions. The engine implementation returns a zeroed placeholder result. The harness implementation scans and measures the repository. | Same-named API and result duplication with materially different behavior. The crate root reexports the harness implementation. |

### Policy lists, provider adapters, and tool schemas

- The full memory-type vocabulary is repeated in `crates/kernel/phoenix-config/src/lib.rs:1633`, `crates/platform/storage/phoenix-storage-contracts/src/memory_substrate.rs:814`, and `crates/plugins/memory/phoenix-memory-cognition-engine/src/cognition_engine/maintenance/forgetting.rs:263`. The copies validate config, validate persisted input and drive capacity eviction. This is an accepted-value policy that can drift.
- Provider stream finalization repeats across nine adapter implementations in `crates/plugins/agents/phoenix-ai-providers/src/providers/azure_openai_responses.rs:269`, `bedrock/mod.rs:239`, `google.rs:102`, `google_vertex.rs:161`, `anthropic/stream.rs:132`, `openai_responses.rs:100`, `mistral/stream.rs:73`, `openai_completions/stream.rs:524`, and `openai_codex_responses/mod.rs:126`. The repeated block maps success and failure into terminal events and records stream failures. Provider-specific request and wire parsing remains local.
- The provider builder fluent methods `api_client`, `map_api_client`, `name`, `custom_models`, and `dynamic_models` have identical bodies in Anthropic, Ollama, and OpenAI model-provider modules. Representative locations are `crates/plugins/models/phoenix-model-providers/src/providers/anthropic.rs:77-110`, `ollama.rs:106-134`, and `openai.rs:186-239`.
- `computer_observe_spec` and `computer_act_spec` are copied verbatim between `crates/plugins/desktop/phoenix-desktop-control/src/tools.rs:839,858` and `crates/plugins/tools/phoenix-tools/src/lib.rs:540,559`. Both the descriptions and JSON schemas match. The desktop-control source labels these specs as copied from `phoenix-tools`. This is duplicate tool catalogue ownership.
- `assets/visualiser/chart_template.html:112-133` and `assets/visualiser/radar_template.html:107-128` repeat the same Chart.js legend label generator and tooltip configuration block. The templates differ in chart-specific behavior around that block.
- The `scripts` compatibility layer contains 28 PowerShell shims and eight MJS shims whose comments identify canonical homes. The PowerShell shim targets named by their comments exist. These duplicate command entry paths while the substantive implementation stays in `powershell/` or the named canonical script.

### Frontend and test-shape duplication

- The generic `ReadResult<T>` union appears in both `frontend/src/components/bots/BotGallery.tsx:89` and `frontend/src/lib/bot-working-status.ts:104` with the same success and error members.
- Bot settings panels repeat the `loading`, `error { reason }`, and `ready` phase union. The exact no-payload union is repeated in `ProvidersKeysPanel.tsx:46` and `SafetyApprovalsPanel.tsx:45`. `PluginsPanel.tsx:40`, `ToolsSkillsPanel.tsx:45`, and `BotModelConfigPanel.tsx:59` use the same phase states, with settings payloads on some `ready` variants.
- Four runtime-config tests repeat the local Ollama provider and `local/llama` model fixture beginning at `crates/hosts/phoenix-api-kernel/src/runtime_config_state.rs:197`, `crates/hosts/phoenix-api/src/lib.rs:7414`, `crates/hosts/phoenix-api/src/runtime_config_state.rs:138`, and `crates/kernel/phoenix-config/src/runtime_config/handle.rs:217`.
- Four board-signal test modules repeat the same `BoardCard` constructor helper at `crates/plugins/proactive/phoenix-proactive/src/board_signals/blocked.rs:86`, `deadline.rs:108`, `review.rs:79`, and `stale.rs:73`.
- The terminal UI integration tests repeat their mock-daemon JSON reader and command dispatcher across 35 headless test files. A second common fixture initializes the same `InteractiveOptions` shape in 30 integration tests. These are test harness clones, while scenario-specific requests and assertions remain test-specific.
- API test modules repeat the local initialize, login, and cookie setup. The initialize request occurs in 15 files under `tests/crates/phoenix-api`. Fourteen share the longer matching login fixture across `agent_memory.rs`, `audit.rs`, `automations.rs`, `captures.rs`, `context_windows.rs`, `evolution.rs`, `groups.rs`, `memory.rs`, `operations.rs`, `sessions.rs`, `skills.rs`, `threads.rs`, `tool_permissions.rs`, and `workflows_and_projects.rs`. `workforce.rs` follows the same flow with fallible propagation instead of the matching `unwrap` sequence.
- SurrealDB endpoint discovery is copied between `crates/hosts/phoenix-api/src/lib.rs:11416-11443` and nine API integration tests. The test copies read `PHOENIX_SURREAL_ENDPOINT` and fall back to `config/endpoints.json`. The matching tests are `autonomy_sentinel_integration.rs`, `bot_control_verbs_integration.rs`, `bot_roster_reachability_integration.rs`, `bot_settings_reachability_integration.rs`, `bot_skills_workspace_integration.rs`, `crud_gap_routes_integration.rs`, `lifecycle_lif2_integration.rs`, `managed_subagent_integration.rs`, and `war_room_lifecycle_integration.rs` under `crates/hosts/phoenix-api/tests`.
- Small storage query row shapes recur under local names. Examples include `Count` in `phoenix-storage-core-repos/src/repositories/core.rs:563`, `phoenix-storage-core-repos/src/repositories/task_dispatch.rs:25`, `phoenix-storage-misc-repos/src/repositories/effects_repository.rs:50`, and `phoenix-storage-work-repos/src/repositories/batch_repository.rs:84`. `DependencyEdge` is repeated in `phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs:312` and `phoenix-storage-work-repos/src/repositories/task_repository.rs:22`. These are low-priority shape matches because each is a small local SurrealDB result projection.

### Additional declaration-shape matches

| Duplication | Evidence | Classification |
|---|---|---|
| Provider cache-cost DTOs | `AnthropicCacheCreationUsage` has the same fields and serde names in `crates/contracts/phoenix-provider-contracts/src/cost.rs:223` and `crates/plugins/agents/phoenix-ai-types/src/cache_pricing.rs:10`. `CostOverrides` has the same `cache_write` field in `crates/contracts/phoenix-provider-contracts/src/cost.rs:195` and `crates/plugins/agents/phoenix-ai-types/src/models.rs:17`. | Provider and agent cost schema mirrors. |
| Proactive outcome enum and methods | `Outcome` has the same variants and matching `as_str` behavior in `crates/plugins/proactive/phoenix-superagent-integrations/src/integrations/stage.rs:9` and `crates/plugins/proactive/phoenix-superagent/src/stage.rs:61`. The integration module documents this as a mirror. | Intentional extraction mirror that can drift. |
| Verification generation flags | `SpecificationFlags` is defined with the same six variants in `crates/verification/engine/lib.rs:12` and `crates/verification/specifications/mod.rs:38`. | Exact enum duplication within one crate. |
| Frontend tool-call DTO | `ToolCall` has the same `id`, `name`, and `arguments` fields in `crates/kernel/phoenix-core/src/message.rs:64` and `rust-frontend/crates/ui-api/src/models.rs:34`. | Backend and UI protocol mirror. |

The type-shape scan also found these small query-result projections:

- `CountRecord` with a `count` field in `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs:52`, `phoenix-storage-memory-records/src/repositories/context_windows.rs:47`, and `cross_session.rs:47`.
- `CountRow` with a `total` field in `crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs:136`, `phoenix-storage-memory-records/src/repositories/memory.rs:2233`, and `crates/plugins/memory/phoenix-graph-engine/src/rag/store.rs:90`.
- `StateCount` in `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs:306` and `phoenix-storage-work-repos/src/repositories/batch_repository.rs:89`.
- `RecordIdRow` in `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/scorecard_repository.rs:201` and `phoenix-storage-swarm-repos/src/delegation_repository.rs:247`.

Keep these classified as local data-shape reuse candidates until query ownership and crate boundaries justify a shared contract.

### Remaining exact Rust type-body matches

The production-only Rust declaration scan found 36 groups with identical struct or enum bodies across files. Higher-impact groups are described above. The remaining body matches are listed here. Matching bodies establish structural duplication, while semantic ownership still needs review.

| Type | Locations | Initial triage |
|---|---|---|
| `ColorCapability` | `crates/plugins/desktop/phoenix-tui-render/src/support/color.rs:8`, `crates/plugins/desktop/phoenix-tui/src/terminal_workspace/color_support.rs:14` | Same terminal color capability values across two desktop crates. |
| `RiskLevel` | `crates/plugins/proactive/phoenix-superagent-core/src/plugins/manifest.rs:15`, `crates/verification/engine/lib.rs:53`, `crates/verification/harness/mod.rs:496` | Same enum shape across plugin-manifest and verification contexts. Confirm whether the risk semantics match. |
| `AuditCursor` | `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:558`, `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/audit_repository.rs:39` | One-field query cursor rows. |
| `BotRunningCount` | `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:580`, `crates/platform/storage/phoenix-storage-core-repos/src/repositories/task_dispatch.rs:94` | Same query projection appears in two modules of one crate. |
| `CountRecord` | `crates/platform/storage/phoenix-storage-core-repos/src/repositories/swarm_repository.rs:63`, `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs:74` | Same `total` row shape. |
| `ExistsRecord` | `crates/platform/storage/phoenix-storage-company-repos/src/repositories/agent_message_repository.rs:33`, `crates/platform/storage/phoenix-storage-core-repos/src/repositories/swarm_repository.rs:67` | One-field existence query rows. |
| `IdParseError` | `crates/kernel/phoenix-core/src/ids.rs:9`, `crates/platform/security/phoenix-security/src/identity/principal.rs:12` | Same error fields in core ID parsing and security principal parsing. |
| `LimitQuery` | `crates/hosts/phoenix-api-collaboration/src/collaboration/peers.rs:26`, `crates/hosts/phoenix-api-company-core/src/company/company.rs:27` | Same optional limit query shape. |
| `ListQuery` | `crates/hosts/phoenix-api-integrations/src/mcp_tasks.rs:162`, `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs:414` | Same optional limit query shape within one host crate. |
| `Package` | `crates/kernel/phoenix-arch-tests/src/boundaries.rs:82`, `crates/kernel/phoenix-arch-tests/src/gates.rs:112` | Same small architecture-test record shape. |
| `Raw` | `crates/kernel/phoenix-arch-tests/src/boundaries.rs:49`, `crates/kernel/phoenix-arch-tests/src/external_boundaries.rs:61` | Same raw boundary input shape within the architecture-test crate. |
| `RawCrate` | `crates/hosts/phoenix-cli/src/ops/crates.rs:7`, `crates/kernel/phoenix-arch-tests/src/gates.rs:1245` | CLI and architecture-test manifest mirror. |
| `SwarmRunningCount` | `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:593`, `crates/platform/storage/phoenix-storage-core-repos/src/repositories/task_dispatch.rs:107` | Same query projection appears twice in one crate. |

### Historical migration DDL repetition

`crates/platform/storage/phoenix-storage-schema/migrations/0117_reapply_deferred_schema_ddl.surql` repeats selected DDL from `0004_core.surql` and `0016_artifact.surql`. Its header explains that earlier deferred statement groups skipped schema DDL while marking migrations applied, so migration 0117 reissues idempotent definitions. This repetition is deliberate repair history. Keep it visible in the audit, and do not delete or rewrite historical migrations as a cleanup shortcut.

This pass remains static. It did not run Rust or frontend verification, exercise live routes, or prove whether mirrored contracts are externally consumed. Exact and shape matches are classified above so follow-up cleanup can preserve intentional compatibility boundaries.

\n