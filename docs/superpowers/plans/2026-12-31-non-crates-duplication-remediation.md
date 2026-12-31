# Non-Crates Duplication Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Identify and safely eliminate real code duplication in the Phoenix codebase outside `crates/` (including the user-requested jscpd Type-4 semantic pass), while preserving behavior and keeping verification gates green.

**Architecture:** Work in small, area-scoped batches (measure -> triage -> refactor -> verify -> commit). Use jscpd as the primary detector (exact + Type-4 semantic `--semantic`) and follow repo policy to confirm real duplicates before refactor; keep one canonical owner per behavior and avoid cross-boundary abstractions. Do not touch `crates/` (user scope) and do not touch vendored upstream skill copies under `.agents/skills/*` except by explicit decision.

**Tech Stack:** jscpd 5.5.0 (`--semantic` Type-4, local `nomic-ai/CodeRankEmbed` model), PowerShell, Node/npm (frontend), Vitest/TS/ESLint frontend gates, repo pre-push gates (`lefthook` / `scripts/qa/pre-push-gate.mjs`), Git.

**Spec:** User request (this session): "using the jscpd type 4 semantic duplication find all the available duplication in the full code base except the crates folder other than find and fix all the duplications" + repo rules in `AGENTS.md` + `docs/CODE_DUPLICATION_DETECTION.md` + `.agents/skills/jscpd/SKILL.md` + `.agents/skills/dry-refactoring/SKILL.md`.

## Baseline (measured 2026-12-31, this session)

- Scope/config: `.jscpd.json` semantics + temp override excluding `**/crates/**` (and existing ignores). Command: `npx -y jscpd@5.5.0 . --config <temp-nocrates.json> --reporters json --output <temp-output> --silent` (exit 1 because threshold 0; scan completed).
- Exact-clone baseline (non-crates): **6531 clones, 84,322 duplicated lines (12.57%), 373,111 duplicated tokens (7.55%), 3,336 files, 24 formats**. Skipped >1MB: `assets/visualiser/assets/mermaid.min.js`, `config/generated/model-catalog.json`, `config/generated/model-pricing.json`, `config/models.toml`.
- Hotspot concentration (clone occurrences): `tests/` 8270, `frontend/` 2159, `docs/` 1180, `qa/` 482, `.agents/` 238, `scripts/` 186, `assets/` 116, `powershell/` 65, `.github/` 42.
- Code-only view (excluding tests/docs/json/md/txt): **759 clone pairs**. Highest-impact real-code candidates: `embeddings_full.rs` (self, root), `scripts/qa/rust-bypass-check.test.mjs` (self), frontend section/component/lib self/cross-file clones (see Task 4-6), `assets/visualiser/*_template.html`, `.github/workflows/production-verification.yml` (self).
- Type-4 semantic (`--semantic`) attempts on full non-crates / `frontend scripts powershell apps deploy config` / `frontend/src` did **not** complete before timeout in this environment (silent long-running embedding pass; model already downloaded: `nomic-ai/CodeRankEmbed`). Semantic results are therefore still required.

## Global Constraints

- Do not touch `crates/` for this remediation (user scope). Do not include unrelated dirty `crates/` edits in commits.
- Preserve existing unrelated worktree edits; never revert/overwrite user changes.
- No unexplained hardcoding/duplication of config; keep one source of truth. Reuse existing owners before adding new helpers (AGENTS.md).
- No test weakening, no gate bypass (`--no-verify`, `LEFTHOOK=0`), no lint suppression/unsafe shortcuts, no "fix" by hiding failures.
- Confirm a finding is real duplication (same contract/behavior) before refactor. Treat Type-4/semantic matches as candidates until read/confirmed.
- Do not refactor vendored upstream skill copies under `.agents/skills/*` as part of this cleanup unless explicitly approved; treat as vendor content (record findings separately).
- Do not treat generated/data/report artifacts (`jscpd-report*`, `jscpd_input.txt`, `.opencode-jscpd*`, generated JSON catalogs/manifests, docs plans) as runtime code duplication to "fix" by abstraction; handle by exclusion/regeneration policy only when justified.
- Every verified change must be committed and pushed per AGENTS.md after required gates pass. If a gate/push fails, fix root cause and re-run until clean.
- Run Cargo commands serialized (`-j 1`, short `CARGO_TARGET_DIR`) if any Rust verification is needed; but this scope should avoid `crates/`.

## Review Focus

- A "semantic clone" that is intentionally different behavior (same shape, different contract) gets merged incorrectly -> confirm behavior/contract before extracting.
- Frontend refactor breaks runtime behavior while TS/lint pass (missing prop wiring / changed event semantics) -> run relevant Vitest + typecheck/lint for touched frontend area.
- Deduping test helpers hides an assertion or changes test meaning -> keep assertions identical or stricter; never weaken.
- Shared template/workflow extraction changes output path/variable names -> verify rendered/consumed behavior (or keep byte-equivalent sections).
- Artifact/generated files are "deduped" in source but regenerated -> exclude/regenerate instead of hand-editing generated outputs.

## Phase 0 - Measurement (Type-4 semantic) and triage inventory

### Task 1: Capture completed Type-4 semantic reports outside `crates/`

**Files:**
- Create: `docs/superpowers/plans/2026-12-31-non-crates-duplication-remediation.md` (this plan)
- Create (local temp, not committed): `%TEMP%/jscpd-nocrates.json` config excluding `**/crates/**`

**Interfaces:**
- Consumes: existing `.jscpd.json` ignore baseline; jscpd 5.5.0 `--semantic` mode.
- Produces: reproducible semantic report artifacts (local/CI artifact, not committed) and a written triage list.

- [ ] **Step 1: Write the temp config (no BOM) excluding `crates/`**

```powershell
$cfg = Join-Path $env:TEMP 'jscpd-nocrates.json'
$content = '{"threshold":0,"minLines":5,"minTokens":30,"reporters":["json","ai"],"gitignore":true,"ignore":["**/crates/**","**/node_modules/**","**/target/**","**/dist/**","**/.git/**","**/.worktrees/**","**/.zwork/**","**/.phoenix/**","**/agent-workspace/**","**/memory/**","**/coverage/**","**/report/**","**/jscpd-report/**","**/.opencode-jscpd*/**","**/skills/.system/**"]}'
[System.IO.File]::WriteAllText($cfg,$content,(New-Object System.Text.UTF8Encoding($false)))
```

- [ ] **Step 2: Run semantic scan per code area (completes, avoids one huge run)**

Run (one at a time, record exit/output):
```powershell
npx -y jscpd@5.5.0 frontend/src --config $cfg --semantic --semantic-scope same --reporters ai --output $env:TEMP/jscpd-semantic-frontend-src
npx -y jscpd@5.5.0 frontend/tests --config $cfg --semantic --semantic-scope same --reporters ai --output $env:TEMP/jscpd-semantic-frontend-tests
npx -y jscpd@5.5.0 scripts --config $cfg --semantic --semantic-scope same --reporters ai --output $env:TEMP/jscpd-semantic-scripts
npx -y jscpd@5.5.0 powershell --config $cfg --semantic --semantic-scope same --reporters ai --output $env:TEMP/jscpd-semantic-powershell
npx -y jscpd@5.5.0 apps deploy config assets --config $cfg --semantic --semantic-scope same --reporters ai --output $env:TEMP/jscpd-semantic-misc
```
Expected: each command exits 0 or 1 (threshold) and writes a report; capture clone counts.

- [ ] **Step 3: Record semantic findings**

Create/update a short triage note in the plan PR/commit message or a local scratch note (not committed if it contains machine paths/PII): for each reported pair mark `real` / `intentional` / `generated-vendor` / `defer`.

- [ ] **Step 4: Commit**

No production code change; commit only the plan/doc if this plan file is newly added and verified.

### Task 2: Build the canonical triage list (exact + semantic)

**Files:**
- Modify: `docs/superpowers/plans/2026-12-31-non-crates-duplication-remediation.md` (append triage table if needed)

**Interfaces:**
- Consumes: semantic reports from Task 1 + exact baseline pairs.
- Produces: an ordered fix backlog with owner file, duplicate file(s), strategy, and verification command.

- [ ] **Step 1: List confirmed-real code pairs (exclude tests/docs/data/vendor first pass)**

Use the exact JSON report and semantic AI reports to select pairs where both sides are runtime/maintained code and behavior matches.

- [ ] **Step 2: Assign strategy per pair**

For each: `extract function`, `extract module/helper`, `parameterize`, `shared template/component`, or `exclude-as-generated` (last only with justification).

- [ ] **Step 3: Verify the list has no crates/vendor/generated runtime-code mistakes**

Check every path starts outside `crates/` and is not `.agents/skills/` vendored upstream example unless explicitly approved.

- [ ] **Step 4: Commit**

Commit plan update only if changed.

## Phase 1 - Frontend source dedupe (highest real-code value)

### Task 3: Extract shared project-inspector row/panel helpers

**Files:**
- Modify: `frontend/src/components/sections/ProjectInspectorSection.tsx`
- Modify: `frontend/src/components/projects/project-overview-panel.tsx`
- Test: `frontend/tests/unit/project-inspector.test.mjs` (and any directly related existing tests)

**Interfaces:**
- Consumes: existing project-inspector types/render helpers.
- Produces: one canonical helper/component for the duplicated inspector row/panel rendering used by both files.

- [ ] **Step 1: Write the failing test**

Add/adjust a focused unit test that renders/constructs the shared helper behavior for the duplicated case (same props -> same output/labels/state).

- [ ] **Step 2: Run test to verify it fails**

Run: `npm --prefix frontend run test:unit -- tests/unit/project-inspector.test.mjs`
Expected: FAIL for the missing helper/new behavior.

- [ ] **Step 3: Implement minimal shared helper**

Create/extend the owning module (prefer `frontend/src/lib/project-inspector.ts` or an existing local component file already owned by this feature) and replace both duplicate blocks with calls.

- [ ] **Step 4: Run test to verify it passes**

Run: `npm --prefix frontend run test:unit -- tests/unit/project-inspector.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/src/components/sections/ProjectInspectorSection.tsx frontend/src/components/projects/project-overview-panel.tsx frontend/src/lib/project-inspector.ts frontend/tests/unit/project-inspector.test.mjs
git commit -m "refactor(frontend): dedupe project inspector panels"
```

### Task 4: Dedupe frontend section self-clones (small local extractions)

**Files:**
- Modify: `frontend/src/components/sections/ProjectInspectorSection.tsx`
- Modify: `frontend/src/components/sections/HarnessLabSection.tsx`
- Modify: `frontend/src/components/sections/MemorySection.tsx`
- Modify: `frontend/src/components/sections/ForgeSection.tsx`
- Modify: `frontend/src/components/sections/ProtocolsSection.tsx`
- Modify: `frontend/src/components/sections/WorkforceSection.tsx`
- Modify: `frontend/src/components/sections/ApexSection.tsx`
- Modify: `frontend/src/components/sections/KanbanSection.tsx`
- Modify: `frontend/src/components/sections/ProactiveSection.tsx`
- Test: existing affected frontend unit tests (section-specific where present)

**Interfaces:**
- Consumes: existing section-local state/props.
- Produces: local helper functions/components only where 2+ blocks are identical and same-contract.

- [ ] **Step 1: Write the failing test**

For the first extracted shared behavior in a section with an existing test, add a case that pins the repeated behavior (e.g. empty/error/rendered row). If no section test exists, add a narrow render/helper test in the closest existing test file.

- [ ] **Step 2: Run test to verify it fails**

Run the targeted Vitest file.
Expected: FAIL.

- [ ] **Step 3: Implement minimal local extraction**

Extract only confirmed-identical blocks; keep names specific (no `renderGeneric*`). Do not create a broad "section framework".

- [ ] **Step 4: Run test to verify it passes**

Run targeted Vitest files for touched sections.
Expected: PASS.

- [ ] **Step 5: Commit**

Commit one section/component area at a time.

### Task 5: Dedupe frontend dropdown/menu/header pairs

**Files:**
- Modify: `frontend/src/components/chat-shell/BotDropdownMenu.tsx`
- Modify: `frontend/src/components/chat-shell/ProjectDropdownMenu.tsx`
- Modify: `frontend/src/components/chat-shell/ProjectContextHeader.tsx`
- Modify: `frontend/src/components/chat/ChatHeader.tsx`
- Modify: `frontend/src/components/FreeCatalogMenu.tsx`
- Modify: `frontend/src/components/ModelMenu.tsx`
- Modify (only if needed): `frontend/src/lib/chat-shell.ts`
- Test: `frontend/tests/unit/chat-shell-dedupe.test.mjs` and related menu/header tests

**Interfaces:**
- Consumes: existing menu item data shapes.
- Produces: small shared presentational helpers where markup/behavior is identical; keep data-specific props explicit.

- [ ] **Step 1: Write the failing test**

Add/extend a unit test covering the shared menu/header behavior that is being extracted.

- [ ] **Step 2: Run test to verify it fails**

Run: `npm --prefix frontend run test:unit -- tests/unit/chat-shell-dedupe.test.mjs`
Expected: FAIL.

- [ ] **Step 3: Implement minimal shared helper**

Extract shared rendering/option mapping only for identical contract; do not merge semantically different menus.

- [ ] **Step 4: Run test to verify it passes**

Run targeted frontend unit tests.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/src/components/chat-shell/BotDropdownMenu.tsx frontend/src/components/chat-shell/ProjectDropdownMenu.tsx frontend/src/components/chat-shell/ProjectContextHeader.tsx frontend/src/components/chat/ChatHeader.tsx frontend/src/components/FreeCatalogMenu.tsx frontend/src/components/ModelMenu.tsx frontend/tests/unit/chat-shell-dedupe.test.mjs
git commit -m "refactor(frontend): dedupe chat shell menus"
```

## Phase 2 - Frontend tests/scripts dedupe (only when it preserves meaning)

### Task 6: Dedupe repeated frontend test helpers

**Files:**
- Modify: selected `frontend/tests/unit/*.test.mjs` and/or `frontend/tests/e2e/runtime.spec.mjs`
- Create/Modify: existing test helper modules under `frontend/tests/` only if already the right owner
- Test: the same touched test files

**Interfaces:**
- Consumes: existing test fixtures/helpers.
- Produces: shared setup/assert helpers for identical arrangements.

- [ ] **Step 1: Write the failing test**

N/A for test-only refactor; instead identify one duplicated block and add no new behavior. Use a "characterization" run: capture current passing test names.

- [ ] **Step 2: Run tests to verify baseline passes**

Run targeted touched test files.
Expected: PASS before refactor.

- [ ] **Step 3: Implement minimal helper extraction**

Extract only identical setup/assertion code; keep test names and assertions intact.

- [ ] **Step 4: Run tests to verify they still pass**

Run the same targeted tests.
Expected: PASS, same coverage/intent.

- [ ] **Step 5: Commit**

Commit by test area (unit/e2e separately).

## Phase 3 - Scripts/workflows/assets/powershell

### Task 7: Dedupe `scripts/qa` self-clones

**Files:**
- Modify: `scripts/qa/rust-bypass-check.test.mjs`
- Modify: `scripts/qa/rust-strictness-ratchet.test.mjs`
- Test: same scripts/tests

**Interfaces:**
- Consumes: existing script test harness.
- Produces: local helper functions for repeated fixture/setup blocks.

- [ ] **Step 1: Baseline run**

Run: `node --test scripts/qa/rust-bypass-check.test.mjs scripts/qa/rust-strictness-ratchet.test.mjs` (or repo's canonical command for these tests)
Expected: PASS.

- [ ] **Step 2: Implement minimal extraction**

Extract repeated setup/assertion helpers inside each file (or a shared QA test helper only if already an established pattern).

- [ ] **Step 3: Run tests to verify pass**

Run the same command.
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add scripts/qa/rust-bypass-check.test.mjs scripts/qa/rust-strictness-ratchet.test.mjs
git commit -m "test(qa): dedupe rust gate script tests"
```

### Task 8: Dedupe workflow/template duplication safely

**Files:**
- Modify: `.github/workflows/production-verification.yml` (only if self-clone is real and safe)
- Modify: `assets/visualiser/chart_template.html`, `assets/visualiser/radar_template.html`, `assets/visualiser/donut_template.html`, `assets/visualiser/treemap_template.html` (only with confirmed shared template owner)

**Interfaces:**
- Consumes: existing workflow callers / visualiser template consumers.
- Produces: no behavior change; reduced duplicated blocks.

- [ ] **Step 1: Confirm consumers**

Locate how visualiser templates/workflow are consumed before editing.

- [ ] **Step 2: Write/define characterization check**

For workflow: YAML parse/validation and diff review. For templates: run existing visualiser tests/verification path or render smoke check used by project.

- [ ] **Step 3: Implement minimal extraction**

Prefer smallest safe extraction (YAML anchors/reusable workflow only if supported by existing pattern; HTML shared fragment only if an existing build/render path exists). Do not invent a new template system.

- [ ] **Step 4: Verify**

Run the characterization checks.
Expected: unchanged behavior/output.

- [ ] **Step 5: Commit**

Commit separately (workflow vs visualiser).

## Phase 4 - Verification, measurement, and delivery

### Task 9: Re-run jscpd and confirm reduction

**Files:**
- No source changes required.

- [ ] **Step 1: Re-run exact scan (non-crates)**

Run: `npx -y jscpd@5.5.0 . --config <temp-nocrates.json> --reporters json --output <temp-output> --silent`
Expected: lower clone/duplication counts than baseline for touched areas.

- [ ] **Step 2: Re-run semantic scans for touched areas**

Run the same per-area `--semantic` commands from Task 1.
Expected: reported semantic clones reduced or remaining items explicitly triaged.

- [ ] **Step 3: Record evidence**

Record command, exit code, before/after counts, and remaining intentional/vendor/generated exceptions.

- [ ] **Step 4: Commit**

Commit docs/evidence only if repo policy expects it in tracked docs; otherwise keep evidence in PR/hand-off.

### Task 10: Full verification and push

**Files:**
- Touched files only.

- [ ] **Step 1: Run targeted gates for touched scope**

Frontend touched: `npm --prefix frontend run typecheck` / relevant `test:unit` / lint as required by repo.
Scripts touched: targeted `node --test ...` / PowerShell tests as applicable.
No `crates/` touched => no Cargo gate required for this scope unless a shared gate demands it.

- [ ] **Step 2: Run required pre-push verification**

Run the repo's required pre-push gate flow (do not bypass). Fix root cause on any failure.

- [ ] **Step 3: Commit verified scope only**

```bash
git status --short
git diff -- <touched-files>
git add <touched-files>
git commit -m "refactor: remove confirmed non-crates duplication"
```

- [ ] **Step 4: Push**

Push the verified commit(s) to the appropriate branch/PR. If push fails, diagnose/fix root cause and retry until push succeeds.

## Out of scope / explicit exclusions

- Any file under `crates/` (user excluded).
- Vendored upstream skill content under `.agents/skills/*` (except reporting).
- Generated/data fixtures/manifests/catalogs and report artifacts unless a regeneration/exclusion policy is the real fix.
- Broad UI framework redesigns or "generic" abstraction layers.

## Acceptance criteria

- Completed jscpd Type-4 semantic scan reports exist for non-`crates` code areas (or explicit per-area completion evidence).
- Every fixed duplication is a confirmed same-contract duplicate with one canonical owner.
- No tests weakened; relevant gates pass with recorded commands/exit codes.
- Exact/semantic duplication counts decrease for touched areas; remaining items are classified (intentional/vendor/generated/deferred) with reason.
- Only verified, scoped commits pushed; no unrelated dirty files included.