# Phoenix Model-Configuration Consolidation Plan

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** End the duplication in Phoenix's model configuration so every model fact has exactly one authority, every rule has exactly one source, and the Rust and JavaScript validators can never disagree again - without removing a single model, provider, alias, profile or operator choice.

**Architecture:** Keep the deliberate authority split (repo-owned facts in `config/models.toml` and `config/providers.toml`, per-machine choices in `%APPDATA%\phoenix\operator.toml`, rules in `config/spec/model-config-invariants.json`) and remove the duplication *around* it: two validator implementations, two generator pipelines, two runtime loaders, and the legacy inline model tables. Each phase is shippable and reversible; nothing is deleted before a parity test proves the replacement identical.

**Tech Stack:** Rust 1.99.1, Cargo workspace, TOML (`toml` crate in Rust, the strict in-repo parser in `scripts/generate-model-config.mjs`), Node 24 `node:test` for script tests, Bun only as the frontend package manager, SurrealDB 4.0.1 client over WebSocket (external server only).

**Spec:** `config/spec/model-config-invariants.json` (invariants I1-I10, stable error codes, declared counts and patterns) and `PHOENIX_BOTTLENECKS.md`.

## Current state (verified 2026-12-05)

| Fact | Authority today | Duplicate / legacy copy |
|---|---|---|
| Model identity, limits, price, capabilities, aliases | `config/models.toml` (8,874 canonical ids, migrated from `config/catalogs/canonical/canonical_models.json`) | `config/generated/model-catalog.json` (6.2 MB cache), `models_generated.rs` in `phoenix-agent-ai`, packaged `include_str!` blobs in `phoenix-config` |
| Provider id, base URL, key env name, protocol | `config/providers.toml` (header records 205 migrated; spec declares 232) | `config/generated/model-catalog.json`, packaged blobs |
| Operator profile/default model/caps | `%APPDATA%\phoenix\operator.toml` (template: `config/operator/models.example.toml`) | `phoenix.toml` inline `default_model`/`eval_model`/`judge_model` and `[[models]]`/`[[providers]]` |
| Validation rules | `config/spec/model-config-invariants.json` | `phoenix-model-config/src/validate.rs` (57 KB) and `scripts/check-model-config.mjs` (29 KB) implement the rules separately |
| Generated rules | `scripts/generate-model-rules.mjs` -> `rules_generated.rs` | no JS consumer yet |
| Runtime loader | `phoenix-config/src/model_config/{loader,locator,service,watch}.rs` | `phoenix-config/src/catalog_loader.rs` (rollback via `PHOENIX_MODEL_CONFIG_V2=off`, removal planned at S5 stage C) |

Known divergences already visible in the evidence:
- The Rust validator emitted `E_LIMIT_INVALID` (zero `context_window`/`max_output_tokens`), but the spec's `codes` list does not declare that code at all - a rule the JS gate cannot see.
- `E_CAP_INVALID` is declared Rust-only, yet capability aliases are also cross-checked in JS.
- The provider count is 232 in the spec but the authority's header records 205 migrated - one of the two numbers is stale.
- The model-authority log repeats "a legacy eval/judge pointer does not resolve; repaired from configured model policy" thousands of times: a repair that should happen once per process is happening per call.

## Target end state (the "no confusion" map)

1. **Facts:** `config/models.toml` + `config/providers.toml` only. Nothing else defines a model or provider fact.
2. **Selections:** `operator.toml` only. `phoenix.toml`'s legacy pointers are *read once and mapped*, never repaired in a loop, and are removed from the file by an operator-approved patch after the S4/S5 cutover.
3. **Rules:** `model-config-invariants.json` only. Both engines consume generated output from it and are parity-tested against one fixture corpus.
4. **Artifacts:** one generator entry point produces every cache and generated module; CI runs it with `--check`; nothing hand-edits a generated file.
5. **Runtime:** one loader (`model_config`). The rollback path survives one documented release, then is deleted together with the packaged blobs (`E_EMBEDDED_CONFIG` must stay impossible).
6. **Catalogue data:** the shipped authorities pass both validators with zero issues.

## Global Constraints

- **No feature deletion.** Every model id, provider, alias, profile, cap and CLI command stays resolvable. Consolidation changes where a fact lives, never whether it exists.
- **Operator configuration is read-only to tooling.** `phoenix.toml`, `.env` and `operator.toml` are never edited by this plan; changes to them are proposed as patches in the final report.
- **Never weaken a test or a validator to get green.** A rule is only removed by an explicit spec decision recorded in `model-config-invariants.json`.
- **External SurrealDB only.** No embedded engine may appear in tests or tooling.
- **Build memory:** `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`, one cargo command at a time.

## Review Focus

Failure modes the tasks must pin, most likely first:

1. **A rule that silently moves from one engine to the other** and stops rejecting a config that previously failed. Pin with the parity corpus (Task 1.3) before any rule is moved.
2. **An alias or default model that stops resolving** after the operator surface is unified. Pin with a resolution test over every alias in `models.toml` (Task 5.2).
3. **A generated artifact that no longer matches its authority** (hash drift). Pin with `generate-model-config.mjs --check` in CI (Task 3.2).
4. **Pricing rounding** when the 1.1 MB pricing cache is regenerated. Pin with a per-model price round-trip fixture (Task 3.1).
5. **A provider fact lost while retiring the packaged blob** (a provider that exists only in the embedded YAML). Pin with a set-equality test between the legacy loader's output and the new loader's output (Task 4.2).

---

## Phase 0: Baseline and freeze

### Task 0.1: Record the model-config baseline

**Files:**
- Create: `docs/consolidation/model-config-baseline.md`
- Read only: `config/models.toml`, `config/providers.toml`, `config/generated/*.json`, `%APPDATA%\phoenix\operator.toml`

**Interfaces:**
- Produces: the exact counts, hashes and issue lists every later phase compares against.

- [ ] **Step 1: Capture counts and hashes**
Run:
```powershell
Get-FileHash config\models.toml,config\providers.toml,config\generated\*.json -Algorithm SHA256
Select-String -Path config\models.toml -Pattern '^\[\[models\]\]' | Measure-Object | Select-Object Count
Select-String -Path config\providers.toml -Pattern '^\[\[providers\]\]' | Measure-Object | Select-Object Count
```
Expected: 8,874 model blocks; the provider count is recorded verbatim (do not assume 205 or 232 yet).
- [ ] **Step 2: Capture both validators' output**
```powershell
& C:\ProgramData\phoenix\bin\phoenix.exe config models doctor 2>&1 | Tee-Object .tmp\models-doctor-before.txt
node scripts/check-model-config.mjs 2>&1 | Tee-Object .tmp\models-js-before.txt
node scripts/generate-model-config.mjs --check 2>&1 | Tee-Object .tmp\models-gen-before.txt
```
Expected: three saved logs. `.tmp` is not committed.
- [ ] **Step 3: Write the baseline table**
For each: model count, provider count, Rust issue codes, JS issue codes, generator drift. Note every code that appears in one engine only.
- [ ] **Step 4: Commit**
```bash
git add docs/consolidation/model-config-baseline.md
git commit -m "docs(model-config): record the consolidation baseline"
```

---

## Phase 1: One rule source, two parity-tested engines

### Task 1.1: Generate the JS rules from the same spec

**Files:**
- Modify: `scripts/generate-model-rules.mjs`
- Create: `scripts/lib/model-rules.generated.mjs` (generated)
- Modify: `crates/contracts/phoenix-model-config/src/rules_generated.rs` (regenerated header only)
- Test: `scripts/generate-model-rules.test.mjs`

**Interfaces:**
- Consumes: `config/spec/model-config-invariants.json` (`patterns`, `codes`, `paths`, `counts`).
- Produces: the same token names in both languages (`ENV_NAME_PATTERN`, `PROVIDER_ID_PATTERN`, `CAPABILITY_STATES`, `SECRET_PREFIXES`, ...) plus `SPEC_SHA256` in each generated file.

- [ ] **Step 1: Write the failing test**
```js
test("both generated rule modules carry the same spec hash and tokens", () => {
  const specHash = sha256Hex(read("config/spec/model-config-invariants.json"));
  const rust = read("crates/contracts/phoenix-model-config/src/rules_generated.rs");
  const js = read("scripts/lib/model-rules.generated.mjs");
  for (const text of [rust, js]) assert.match(text, new RegExp(specHash));
  assert.match(js, /export const ENV_NAME_PATTERN = "\^\[A-Z0-9\]/);
});
```
- [ ] **Step 2: Run it to verify it fails**
Run: `node --test scripts/generate-model-rules.test.mjs`
Expected: FAIL - `scripts/lib/model-rules.generated.mjs` does not exist.
- [ ] **Step 3: Implement**
Emit both files from one parse of the spec. Keep the Rust output byte-identical except for the added `SPEC_SHA256` line.
- [ ] **Step 4: Run to verify it passes**
Run: `node scripts/generate-model-rules.mjs --check && node --test scripts/generate-model-rules.test.mjs`
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add scripts/generate-model-rules.mjs scripts/lib/model-rules.generated.mjs crates/contracts/phoenix-model-config/src/rules_generated.rs
git commit -m "refactor(model-config): generate Rust and JS rules from the shared spec"
```

### Task 1.2: Move the JS checker onto the generated rules

**Files:**
- Modify: `scripts/check-model-config.mjs`
- Test: `scripts/check-model-config.test.mjs`

**Interfaces:**
- Consumes: `scripts/lib/model-rules.generated.mjs`.
- Produces: `checkModelConfig(root)` unchanged in shape `{ passed, failed, issues, warnings }`.

- [ ] **Step 1: Write the failing test**
```js
test("the JS checker uses the generated secret prefixes", () => {
  const source = read("scripts/check-model-config.mjs");
  assert.doesNotMatch(source, /const LEAKED =/);
  assert.match(source, /SECRET_PREFIXES/);
});
```
- [ ] **Step 2: Run it to verify it fails**
Run: `node --test scripts/check-model-config.test.mjs`
Expected: FAIL.
- [ ] **Step 3: Implement**
Replace each spec-owned literal with the generated token. Keep JS-only checks (file discovery, JSON-schema validation `E_SCHEMA`, artifact hashes `E_HASH_MISMATCH`, template parity `E_ENV_TEMPLATE_PARITY`) and mark each with a `// JS-only: <code>` comment.
- [ ] **Step 4: Run to verify it passes**
Run: `node --test scripts/check-model-config.test.mjs && node scripts/check-model-config.mjs`
Expected: PASS, issue set identical to `.tmp\models-js-before.txt`.
- [ ] **Step 5: Commit**
```bash
git add scripts/check-model-config.mjs scripts/check-model-config.test.mjs
git commit -m "refactor(model-config): drive the JS gate from the shared rule spec"
```

### Task 1.3: The parity corpus

**Files:**
- Create: `config/spec/fixtures/model-config-parity/<case>/models.toml`, `providers.toml`, `operator.toml`, `expected.json`
- Create: `scripts/model-config-parity.test.mjs`
- Modify: `crates/contracts/phoenix-model-config/src/validate.rs` (test module only)

**Interfaces:**
- Consumes: `ConfigIssue { code, path, message }` (Rust) and the JS issue list.
- Produces: `expected.json` per case: `{ "codes": [["<path>", "<code>"], ...] }`, sorted.
- Produces (Rust test helper): `fn parity_issues(case: &str) -> Vec<(String, &'static str)>`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn every_parity_fixture_gets_the_expected_verdict() {
    for case in load_cases() {
        let mut rust: Vec<_> = parity_issues(&case)
            .into_iter()
            .map(|(path, code)| (path, code.to_string()))
            .collect();
        rust.sort();
        assert_same_outcome(rust, case.expected, &case.name);
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`
Expected: FAIL - fixtures and `parity_issues` do not exist.
- [ ] **Step 3: Implement**
Add one case per declared code with both engines (see the spec's `codes[].engines`), plus boundary cases: zero limits, secret-looking id, duplicate alias, cap above canonical, unresolved default, provider with two URLs, env name with a lowercase letter. The JS test writes its verdict into each case's `expected.json` on first run (`--update`), and thereafter both suites compare against it. Use the shared parity helper (create it if the workspace does not have it yet):
```rust
pub fn assert_same_outcome<T: PartialEq + std::fmt::Debug>(left: T, right: T, context: &str) {
    assert_eq!(left, right, "parity mismatch: {context}");
}
```
- [ ] **Step 4: Run both suites**
Run: `node --test scripts/model-config-parity.test.mjs; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`
Expected: PASS. Any mismatch is a finding: either fix the weaker engine or record a spec decision - never delete the fixture.
- [ ] **Step 5: Commit**
```bash
git add config/spec/fixtures/model-config-parity scripts/model-config-parity.test.mjs crates/contracts/phoenix-model-config
git commit -m "test(model-config): pin Rust/JS parity on a shared fixture corpus"
```

### Task 1.4: Reconcile the declared codes with the engines

**Files:**
- Modify: `config/spec/model-config-invariants.json` (`codes`)
- Modify: `crates/contracts/phoenix-model-config/src/validate.rs` (only where a code is renamed or declared engine-specific)

- [ ] **Step 1: Compare the spec's `codes` with what each engine actually emits**
Run the baseline logs from Phase 0.
Expected: every emitted code is declared, and every declared code is emitted by at least one engine on a fixture.
- [ ] **Step 2: Decide each discrepancy explicitly**
For `E_LIMIT_INVALID`: declare it in the spec with `engines: ["js","rust"]` and add it to the JS checker (or rename it to an existing declared code). No undocumented codes remain.
- [ ] **Step 3: Run both gates**
Run: `node scripts/check-model-config.mjs; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`
Expected: PASS with the parity corpus.
- [ ] **Step 4: Commit**
```bash
git add config/spec/model-config-invariants.json crates/contracts/phoenix-model-config
git commit -m "fix(model-config): reconcile declared error codes with both engines"
```

---

## Phase 2: A clean shipped catalogue

### Task 2.1: Fix every issue the validators report on the authorities

**Files:**
- Modify: `config/models.toml` (only offending blocks)
- Modify: `config/providers.toml` (only offending blocks)
- Test: Phase 1 parity corpus + the live `doctor` output

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_shipped_authorities_validate_clean() {
    let issues = validate_all(&shipped_config()).unwrap_or_default();
    assert!(issues.is_empty(), "{issues:#?}");
}
```
- [ ] **Step 2: Run it and record every issue**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1`
Expected: FAIL with the full issue list (zero limits, secret-looking ids, invalid capability aliases, provider count).
- [ ] **Step 3: Implement**
- Zero `context_window`/`max_output_tokens`: replace with the provider's documented conservative limit; never invent a huge value.
- Secret-looking `canonical_id`/`upstream_name`: these are false positives on public model names; if so, narrow the pattern in the spec **and** add the exact string as an accepted fixture - do not rename a public model id.
- Invalid capability alias state: point the alias at a capability, not at another model id.
- Provider count: count `[[providers]]` blocks; if 232, update nothing but the stale header comment; if 205, decide in the spec whether 232 is the target and add the missing providers with verified URLs - never fabricate an endpoint.
- [ ] **Step 4: Run to verify it passes**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -j 1; node scripts/check-model-config.mjs; & C:\ProgramData\phoenix\bin\phoenix.exe models list`
Expected: PASS and the default model still resolves.
- [ ] **Step 5: Commit**
```bash
git add config/models.toml config/providers.toml config/spec/model-config-invariants.json
git commit -m "fix(model-config): make the shipped authorities validate clean"
```

---

## Phase 3: One generator pipeline

### Task 3.1: Prove the caches are deterministic

**Files:**
- Modify: `scripts/generate-model-config.mjs` (only if a non-determinism is found)
- Test: `scripts/generate-model-config.test.mjs`

- [ ] **Step 1: Write the failing test**
```js
test("regenerating twice produces byte-identical artifacts", () => {
  const first = runGenerator(tmp());
  const second = runGenerator(tmp());
  assert.deepEqual(first.hashes, second.hashes);
  assert.deepEqual(first.pricing["openrouter/nvidia/nemotron-3.5-lightning:free"], second.pricing["openrouter/nvidia/nemotron-3.5-lightning:free"]);
});
```
- [ ] **Step 2: Run it**
Run: `node --test scripts/generate-model-config.test.mjs`
Expected: PASS or FAIL with the unstable field named.
- [ ] **Step 3: Implement**
If unstable (map ordering, float formatting), sort keys and format floats with one documented rule. Add a per-model price round-trip: parse the generated value back and compare it to the TOML source rate.
- [ ] **Step 4: Run to verify it passes**
Run: `node --test scripts/generate-model-config.test.mjs && node scripts/generate-model-config.mjs --check`
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add scripts/generate-model-config.mjs scripts/generate-model-config.test.mjs
git commit -m "test(model-config): pin deterministic generated artifacts"
```

### Task 3.2: One command for every model-config artifact

**Files:**
- Create: `scripts/model-config.mjs`
- Modify: `.github/workflows/hardcode-check.yml` (call the unified command)
- Modify: `frontend/package.json` only if a script alias is needed

**Interfaces:**
- Produces: `node scripts/model-config.mjs [generate|check]` which runs, in order: `generate-model-rules`, `generate-model-config`, then the Rust rule-file check.

- [ ] **Step 1: Write the failing test**
```js
test("the unified command runs both generators in check mode", () => {
  const result = spawnSync("node", ["scripts/model-config.mjs", "check"]);
  assert.equal(result.status, 0);
  assert.match(result.stdout, /model-rules: ok/);
  assert.match(result.stdout, /model-config: ok/);
});
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL - `scripts/model-config.mjs` does not exist.
- [ ] **Step 3: Implement**
The script is a thin orchestrator: no rule logic of its own, it shells out to the two generators and fails on the first non-zero exit.
- [ ] **Step 4: Run to verify it passes**
Run: `node --test scripts/model-config.test.mjs && node scripts/model-config.mjs check`
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add scripts/model-config.mjs scripts/model-config.test.mjs .github/workflows/hardcode-check.yml
git commit -m "build(model-config): one command generates every model artifact"
```

---

## Phase 4: One runtime loader

### Task 4.1: Map every legacy-loader caller

**Files:**
- Create: `docs/consolidation/legacy-model-loader-callers.md`

- [ ] **Step 1: Find the callers**
Run: `rg -l "catalog_loader|PHOENIX_MODEL_CONFIG_V2|model_catalog_text|profile_catalog_text" crates`
Expected: the complete file list is written into the doc, with each caller classified: *new path already available* or *needs a new-path equivalent*.
- [ ] **Step 2: Commit**
```bash
git add docs/consolidation/legacy-model-loader-callers.md
git commit -m "docs(model-config): map legacy loader callers"
```

### Task 4.2: Prove the new loader returns every legacy fact

**Files:**
- Create: `crates/kernel/phoenix-config/tests/loader_parity.rs`
- Test: same file

**Interfaces:**
- Consumes: `catalog_loader::{model_catalog, profile_catalog}` (legacy) and `model_config::{loader, locator}` (new).
- Produces: set-equality assertions per fact class (`canonical_id`, `provider`, `base_url`, `api_key_env`, `context_window`, `max_output_tokens`).

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_new_loader_returns_every_legacy_model_and_provider() {
    let legacy = catalog_loader::model_catalog();
    let modern = model_config::loader::load().expect("the authority loads");
    for id in legacy.ids() {
        assert!(modern.contains(&id), "legacy-only model id {id}");
    }
    for provider in legacy.provider_ids() {
        assert!(modern.provider_ids().contains(&provider), "legacy-only provider {provider}");
    }
}
```
- [ ] **Step 2: Run it to verify the result**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config -j 1`
Expected: PASS or a list of legacy-only facts. Each legacy-only fact is migrated into the authority (or explicitly dropped with an operator decision recorded in the doc) - never silently lost.
- [ ] **Step 3: Commit**
```bash
git add crates/kernel/phoenix-config/tests/loader_parity.rs
git commit -m "test(model-config): prove the new loader covers the legacy catalogue"
```

### Task 4.3: Remove the packaged blobs after one documented rollback release

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs`, `profile.rs` (the `include_str!` packaged blobs)
- Delete: `crates/kernel/phoenix-config/src/catalog_loader.rs` (only when Task 4.2 proves parity and no caller from Task 4.1 remains)

- [ ] **Step 1: Verify the rollback window is documented**
The previous release binary remains the rollback; the doc records the release it was verified in.
- [ ] **Step 2: Remove one item at a time and rebuild**
Run after each: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-cli -j 1`
Expected: PASS after each removal; revert a single removal on failure.
- [ ] **Step 3: Commit**
```bash
git add crates/kernel/phoenix-config
git commit -m "refactor(model-config): retire the legacy model loader and packaged blobs"
```

---

## Phase 5: One operator surface

### Task 5.1: Resolve the legacy pointers once

**Files:**
- Modify: `crates/kernel/phoenix-config/src/model_authority.rs`
- Test: same file (test module)

**Interfaces:**
- Produces: `fn resolve_legacy_pointer(&self, pointer: &str) -> Option<String>` cached per process; the repair warning is emitted at most once per distinct pointer.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_legacy_pointer_repair_warns_once_per_pointer() {
    let authority = authority_from(default_config());
    let _ = authority.resolve_legacy_pointer("default-chat");
    let _ = authority.resolve_legacy_pointer("default-chat");
    assert_eq!(authority.repair_warnings_for_test("default-chat"), 1);
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config -j 1`
Expected: FAIL - the counter does not exist (today the warning repeats per call, thousands of times in the log).
- [ ] **Step 3: Implement**
Cache the resolution in a `OnceLock`/`Mutex<HashMap>` keyed by the raw pointer; emit the warning on the first insertion only. Behavior is unchanged - the same canonical id is returned.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/kernel/phoenix-config/src/model_authority.rs
git commit -m "fix(model-config): resolve each legacy pointer once"
```

### Task 5.2: Prove every alias and default still resolves

**Files:**
- Create: `crates/kernel/phoenix-config/tests/model_resolution.rs`

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn every_alias_and_default_resolves_to_a_canonical_id() {
    let resolved = model_authority::resolve_all().expect("authority loads");
    for alias in resolved.aliases() {
        assert!(resolved.canonical(alias).is_some(), "alias {alias} does not resolve");
    }
    assert!(resolved.canonical(&resolved.default_model()).is_some());
}
```
- [ ] **Step 2: Run it to verify it fails or passes**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config -j 1`
Expected: PASS if the authority is healthy; otherwise the failing alias names the data defect to fix in Phase 2.
- [ ] **Step 3: Commit**
```bash
git add crates/kernel/phoenix-config/tests/model_resolution.rs
git commit -m "test(model-config): every alias and default resolves"
```

### Task 5.3: Propose the operator-config patch (not applied by tooling)

**Files:**
- Create: `docs/consolidation/operator-config-patch.md`

- [ ] **Step 1: Write the proposed patch**
Show the exact diff for `phoenix.toml` (remove the legacy `[[models]]`/`[[providers]]` inline tables and the `eval_model`/`judge_model` pointers) and for `operator.toml` if a value must be copied first. It is a proposal: this plan never edits those files.
- [ ] **Step 2: Commit**
```bash
git add docs/consolidation/operator-config-patch.md
git commit -m "docs(model-config): propose the operator-config cutover patch"
```

---

## Phase 6: Final verification

### Task 6.1: Full gates and capability retention

- [ ] **Step 1: Both model gates**
Run: `node scripts/model-config.mjs check; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-config -p phoenix-config -j 1`
Expected: PASS.
- [ ] **Step 2: Runtime sanity**
Run: `& C:\ProgramData\phoenix\bin\phoenix.exe models list` and `& ... models providers`
Expected: the same ids as `.tmp/models-before.txt` from the baseline.
- [ ] **Step 3: Workspace gate**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace -j 1`
Expected: PASS.
- [ ] **Step 4: Capability retention**
Run: `node scripts/production-inventory.mjs` and diff against `docs/consolidation/model-config-baseline.md`.
Expected: no model id, provider, alias, profile or command disappears.
- [ ] **Step 5: Docs**
Update `docs/ARCHITECTURE.md` (toolchain/authority lines) and `PHOENIX_BOTTLENECKS.md` (this plan's link), then:
```bash
git add docs/STATUS.md docs/ARCHITECTURE.md PHOENIX_BOTTLENECKS.md
git commit -m "docs(model-config): record the consolidated authority map"
```

---

## Execution notes

- Phases 1-2 are pure logic + data and can run while the runnable binary build is in progress; Phases 4-5 need a compiled workspace.
- Never run two cargo commands at once on this host, and never against a second target directory.
- `config/models.toml` is 4.3 MB: edit it with targeted substitutions, and re-run the validator after every batch so a bad edit never hides in the noise.
- Every parity mismatch is either an engine bug or a spec decision. Record it; never delete the fixture.
