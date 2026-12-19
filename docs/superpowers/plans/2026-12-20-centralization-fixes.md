# Centralization Fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every remaining hardcoded value in Phoenix either derive from its authority or carry a reviewed, reasoned exception, and leave the two hardcode gates agreeing on one exception list.

**Architecture:** Real fixes first (product version, table literals, target dir, dev ports), then comment/fixture cleanup, then the gate consolidation with the existing `config/centralization-exceptions.json` as the single reviewed authority, then the exception entries for literals that cannot be dynamic, then a full gate run.

**Tech Stack:** Rust workspace, PowerShell gates, Node checkers (`inventory-literals`, `check-table-literals`, `sync-version`), Tauri (frontend/src-tauri).

**Spec:** No separate spec file. This plan implements the 2026-12-19/20 hardcode sweep results (six gates) recorded in this session and the authorities named by `AGENTS.md` rule 1.

## Global Constraints

- Never weaken a gate, test or assertion to make a check pass.
- An exception entry needs an exact file path (never a directory or glob that would cover future files), a kind, and a reason. "KNOWN DEBT" prefixes stay honest.
- `config/versions.json`, `config/endpoints.json`, `config/owner.json`, `config/repo.json` are the only authorities; do not create a second one.
- Preserve the operator's uncommitted edits; touch only the files a task names.
- No commit or push without explicit authorization.
- Gates: `node scripts/centralization/inventory-literals.mjs --check`, `node scripts/centralization/check-table-literals.mjs --check`, `node scripts/version/sync-version.mjs --check`, `node scripts/config-schema-check.mjs`, `powershell/qa/gates/verify-hardcodes.ps1`, `powershell/qa/gates/check-endpoint-drift.ps1`, `powershell/qa/gates/qa-plugin-format.ps1`, `node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs`, `tests/qa-gates/gate_self_test.ps1`.
- Rust edits need their `cargo check`/`cargo test` gate with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`; Cargo commands are serialized against any running container build.

## Review Focus

1. An allowlist entry that would also cover a future production literal (path must be exact; a new file under an allowed directory must still fail).
2. A fixture "fix" that dodges the scanner while reducing what the test proves (the scanner self-test must keep failing on planted secrets).
3. Consolidating the gates but silently dropping a pattern category (repo-slug, owner-scope, model-id, wildcard-bind, probe-port must all survive).
4. A generated document edited by hand instead of regenerated from its authority.
5. `env!("CARGO_PKG_VERSION")` asserted against a crate version that is not the product version.

---

### Task 1: Tauri gateway version from the crate

**Files:**
- Modify: `frontend/src-tauri/src/gateway.rs` (six "hardcoded product version" sites: 478, 493, 495, 506, 515, 708)

**Interfaces:**
- Consumes: the crate's `CARGO_PKG_VERSION` (kept equal to `config/versions.json` phoenix by `scripts/version/sync-version.mjs`).
- Produces: no literal product version in the Tauri gateway.

- [ ] Confirm the crate version: `Select-String -Path frontend/src-tauri/Cargo.toml -Pattern '^version'` and compare with `config/versions.json` `phoenix`. If they differ, stop: the fix is to sync the crate version first, not to change the assertion.
- [ ] Replace every `"0.1.0".to_string()` / `"0.1.0"` version expectation with `env!("CARGO_PKG_VERSION").to_string()` (or the borrowed form the surrounding type needs).
- [ ] Run: `node scripts/version/sync-version.mjs --check`. Expected: exit 0, no violations.
- [ ] Heavy gate (serialized): `cargo check -p <tauri crate name> --all-targets -j 1` with `CARGO_TARGET_DIR=C:\phx-t`. Expected: exit 0.

### Task 2: Usage repository table literals

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/usage_repository.rs` (3 literals, baseline 2)

**Interfaces:**
- Consumes: the `schema::<NAME>_TABLE` constants from `phoenix-storage-schema`.
- Produces: zero table-name literals in that file.

- [ ] Identify the 3 literals and the matching constants.
- [ ] Replace each literal with its constant.
- [ ] Run: `node scripts/centralization/check-table-literals.mjs --check`. Expected: exit 0.
- [ ] Heavy gate (serialized): `cargo check -p phoenix-storage-misc-repos --all-targets -j 1` with `CARGO_TARGET_DIR=C:\phx-t`. Expected: exit 0.

### Task 3: Target directory from the environment

**Files:**
- Modify: `rust-frontend/scripts/verify.ps1:17`

**Interfaces:**
- Consumes: `CARGO_TARGET_DIR` / `PHOENIX_TARGET_DIR` env (same precedence as `powershell/dev/dev-backend.ps1` and `powershell/shared/Phoenix.Config.ps1`).
- Produces: no machine path default.

- [ ] Replace `[string]$TargetDir = "C:\phx-t"` with a default resolved from `$env:CARGO_TARGET_DIR`, then `$env:PHOENIX_TARGET_DIR`, then `Join-Path $env:TEMP 'phoenix-target'` (one expression, no drive literal).
- [ ] Run: `powershell -ExecutionPolicy Bypass -File powershell/qa/gates/verify-hardcodes.ps1`. Expected: the `rust-frontend/scripts/verify.ps1` line is gone.

### Task 4: Dev ports into the endpoints authority

**Files:**
- Modify: `config/endpoints.json`, `config/schema/endpoints.schema.json`, `powershell/shared/Phoenix.Config.ps1`, `powershell/dev/dev-backend.ps1`, `powershell/dev/dev-environment.ps1`

**Interfaces:**
- Consumes: `config/endpoints.json` as the port authority.
- Produces: `$script:DevBackendPort` in `Phoenix.Config.ps1` and no literal `8281`/`8000` in the dev scripts.

- [ ] Add `"dev_backend": 8281` to `config/endpoints.json` and the matching integer property to `config/schema/endpoints.schema.json` (read the existing port properties first and copy their shape).
- [ ] In `Phoenix.Config.ps1`, add `$script:DevBackendPort` with the same `PHOENIX_DEV_BACKEND_PORT` override pattern the other ports use.
- [ ] In `dev-backend.ps1`, dot-source the config before resolving the default: keep `[int]$Port = 0` and set `if ($Port -eq 0) { $Port = $script:DevBackendPort }`.
- [ ] In `dev-environment.ps1:11`, replace the literal endpoint in the comment with "the configured endpoint (`config/endpoints.json`)".
- [ ] Run: `node scripts/config-schema-check.mjs`. Expected: exit 0, `config/endpoints.json` PASS.
- [ ] Run: `node scripts/centralization/inventory-literals.mjs --check`. Expected: no `8281`/`8000` dev-script lines.

### Task 5: Comment and example literals

**Files:**
- Modify: `powershell/build/Enable-Sccache.ps1:9`, `bacon.toml:5`

**Interfaces:**
- Consumes: nothing; these are documentation strings.
- Produces: no drive-letter example paths.

- [ ] Rewrite the sccache usage example to `-CacheDir $env:SCCACHE_DIR` (or the parameter's documented env name).
- [ ] Rewrite the bacon example to `<short, space-free target path>` with no drive letter.
- [ ] Run: `powershell -ExecutionPolicy Bypass -File powershell/qa/gates/verify-hardcodes.ps1`. Expected: both lines gone.

### Task 6: Scanner self-test without a planted secret literal

**Files:**
- Modify: `scripts/centralization/inventory-literals.test.mjs` (line 88 fake OpenRouter key; line 6 stale version fixture)

**Interfaces:**
- Consumes: `config/versions.json` and a runtime-built fake key.
- Produces: a self-test that still proves the scanner detects secrets, from source that contains none.

- [ ] Build the fixture at runtime: `const fakeKey = "sk-or-v1-" + "0123456789abcdef".repeat(2);` and pass it into `scanText` (the assertion on the detected entry stays).
- [ ] Replace the stale `{ rust: '1.99.1', node: '24.21.0', bun: '1.4.4', ... }` fixture with values read from `config/versions.json` (or obviously synthetic `'9.9.9'` values if the test only needs distinctness - state why in a comment).
- [ ] Run: `node --test scripts/centralization/inventory-literals.test.mjs`. Expected: pass.
- [ ] Run: `powershell -ExecutionPolicy Bypass -File powershell/qa/gates/verify-hardcodes.ps1`. Expected: the planted-key line is gone.

### Task 7: One reviewed exception authority for both gates

**Files:**
- Modify: `powershell/qa/gates/check-endpoint-drift.ps1` (inline `Allow` list, lines ~40-45), `config/centralization-exceptions.json`

**Interfaces:**
- Consumes: `config/centralization-exceptions.json` (the same file `inventory-literals.mjs` reads).
- Produces: `check-endpoint-drift.ps1 -ExceptionsPath` defaulting to that file; the union of the current inline allowlist and the JSON entries, with every category kept.

- [ ] Inventory the inline `Allow` entries and the pattern categories in `check-endpoint-drift.ps1` (phoenix-port, dev-ui-port, probe-port, surreal-port, ollama-port, lm-studio-port, wildcard-bind, model-id, owner-scope, tool-version, repo-slug).
- [ ] Add an `-ExceptionsPath` parameter (default `config/centralization-exceptions.json`); load `exceptions`, match by exact path/glob + kind + value, and treat matches as approved. Keep the existing inline list as a fallback during the transition.
- [ ] Confirm no pattern category is removed: the script's `$Patterns` array is unchanged.
- [ ] Run: `powershell -ExecutionPolicy Bypass -File tests/qa-gates/gate_self_test.ps1`. Expected: planted literals still fail, allowlisted ones pass.
- [ ] Run: `powershell -ExecutionPolicy Bypass -File powershell/qa/gates/check-endpoint-drift.ps1`. Expected: fewer unapproved literals, none newly approved by a broad glob.

### Task 8: Reviewed exception entries

**Files:**
- Modify: `config/centralization-exceptions.json` (only), plus `scripts/inventory/generate-facts.mjs` if it hardcodes the slug instead of reading an authority.

**Interfaces:**
- Consumes: Task 7's consolidated matching.
- Produces: a gate-clean tree with every exception reasoned.

- [ ] Run `node scripts/inventory/generate-facts.mjs --check` (or its documented check mode) to see whether `docs/PROJECT_FACTS.json` is stale or generated correctly. If the generator hardcodes the repository slug, change it to read `config/repo.json`; then regenerate instead of hand-editing.
- [ ] Add exact-path entries with reasons for: `.github/ISSUE_TEMPLATE/config.yml` (repo-slug; GitHub reads static YAML), `docs/PROJECT_FACTS.json` and `docs/project-facts.schema.json` (generated/reference), `assets/visualiser/assets/mermaid.min.js` (vendored bundle), `config/centralization-exceptions.json` (the checker scans its own list), `scripts/centralization/inventory-literals.test.mjs` (scanner self-test), `tests/qa-gates/gate_self_test.ps1` (planted literals are the test), `crates/hosts/phoenix-cli/src/config/mod.rs` (wildcard-bind validation rule), the owner-scope fixtures (`tests/crates/phoenix-storage-surrealdb/schema_invariants.rs`, `crates/hosts/phoenix-api/tests/bot_roster_reachability_integration.rs`), the model-id fixture (`frontend/tests/unit/chat-restore.test.mjs`), and the loopback literals in tests (`powershell/tests/Measure-TrayReadiness.ps1`, `powershell/tests/Phoenix.Surreal.Tests.ps1`, `powershell/dev/dev-environment.ps1` if Task 4 leaves any).
- [ ] Never add a directory or a `*` value for a production source path; test/asset/doc paths only.
- [ ] Run both checkers. Expected: exit 0 each.

### Task 9: Full gate run and evidence

**Files:** none (verification only).

- [ ] Run, in this order, recording each exit code: `node scripts/centralization/inventory-literals.mjs --check`; `node scripts/centralization/check-table-literals.mjs --check`; `node scripts/version/sync-version.mjs --check`; `node scripts/config-schema-check.mjs`; `powershell/qa/gates/verify-hardcodes.ps1`; `powershell/qa/gates/check-endpoint-drift.ps1`; `node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs`.
- [ ] For any gate that cannot run (e.g. the SurrealQL CLI step), write `blocked` with the reason; never count it as passed.
- [ ] Append the command/exit-code table to the session ledger.

---

## Deferred Decisions

| Item | Why |
|---|---|
| Removing `check-endpoint-drift.ps1` entirely | Consolidation into one implementation would be a larger rewrite; Task 7 keeps both pattern sets with one exception authority, which removes the disagreement without losing coverage. |
| Allowlisting the vendored mermaid asset vs excluding it from scans | The exact-path exception is the minimal change; excluding a whole asset directory could hide future files. |
| `kiri-exp` context cleanup | Outside this task; the operator owns that experimental engine. |
