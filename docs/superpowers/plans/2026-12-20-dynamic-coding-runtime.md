# Dynamic Coding Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Extend Phoenix's dynamic-coding surfaces with a configurable Code Mode execution policy and execution report, dependency-ordered plugin hot reloads, and observable plugin-registry status, without changing any default behavior.

**Architecture:** Three independently shippable phases. Phase 1 adds policy and reporting types to `phoenix-code-mode`, plumbs two settings through `phoenix-config` and `phoenix-host-composition`, and enforces the policy inside the existing `code_mode` tool in `phoenix-tools`. Phase 2 adds a pure topological-order module to `phoenix-plugins` and makes `PluginReloader::reload_all` dependency-aware while keeping a deterministic fallback. Phase 3 exposes a registry status snapshot on `PluginRegistryHandle` and stops `phoenix-hooks` from swallowing I/O errors. Every phase stays inside its owning crate and behind existing plugin boundaries.

**Tech Stack:** Rust 2021 (MSRV 1.87), tokio, `boa_engine` (Code Mode sandbox), serde/serde_json, thiserror, tempfile (tests).

**Spec:** No standalone spec document. The scope was agreed in conversation on 2026-12-20 and grounded in the repository survey below; the Program Map is the working spec.

## Program Map

Dynamic coding in Phoenix spans several independent subsystems. This plan covers the first three lines end-to-end; the remaining lines are follow-on plans, not tasks here.

| Surface | Exact location | Coverage |
|---|---|---|
| Runtime code execution (agent-written code) | `crates/plugins/tools/phoenix-code-mode/`, `crates/plugins/tools/phoenix-tools/src/code_mode.rs` | **Phase 1** |
| Plugin registration and hot reload | `crates/kernel/phoenix-plugins/src/{host,registry,declarative,factory,plugin_reload,plugin_registry_handle}.rs` | **Phase 2** |
| Event hooks and registry status | `crates/plugins/governance/phoenix-hooks/`, `plugin_registry_handle.rs` | **Phase 3** |
| Runtime configuration reload | `crates/kernel/phoenix-config/src/runtime_config/{watch,coordinator,snapshot,handle}.rs` | Follow-on: coordinator/watch already exist; consuming sections in host services is a separate plan |
| Skills and MCP capability discovery | `crates/plugins/tools/phoenix-skills/`, `crates/plugins/tools/phoenix-mcp/` | Follow-on plan |
| Evolution and learning self-adaptation | `crates/plugins/learning/phoenix-evolution/`, `crates/plugins/learning/phoenix-learning/` | Follow-on plan |
| Declarative plugins and recipes | `phoenix-plugins/src/{registry,declarative}.rs`, `crates/plugins/scheduling/phoenix-recipes/` | Follow-on plan |

## Global Constraints

- Phoenix uses one external SurrealDB server (`ws://`, normally `127.0.0.1:8000`). Never add embedded storage features (`kv-mem`, `kv-surrealkv`, `embedded-db`) to any manifest, and never use `mem://` or a local-file datastore to make a test pass.
- Backend features go through the plugin host and plugin SDK. No parallel registry, no host-level feature branch, no bypass of plugin lifecycle, permissions, configuration or observability.
- Code Mode is the only sanctioned runtime code-execution surface. Do not add another interpreter or an `eval` path.
- No `#[allow]`, `#![allow]`, `#[expect]`, lint-level overrides, `unsafe`, `transmute`, or unchecked operations. Fix diagnostics at the cause.
- No `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!` in production code. Tests follow the crate's existing test conventions.
- Never weaken or delete a test. No `#[ignore]`, `-- --skip`, or filters that match nothing.
- Edition 2021, MSRV 1.87, pinned toolchain from `rust-toolchain.toml`.
- Every Cargo gate runs with a short space-free target dir and one job: `$env:CARGO_TARGET_DIR='C:\phx-t'` then `-j 1`. Report the exact command and exit code.
- Preserve current behavior by default: the new Code Mode knobs default to `Allow` and `report = false`; reload ordering falls back to the existing stable id order.
- Local commits only when this run is authorized to commit; never push. `phoenix.toml`, `.env` and `operator.toml` are read-only to tooling.

## Review Focus

These are the five failure modes this plan's spec implies but no single feature line names. Each gets a test in the task that owns the code.

1. A computed tool name (`tools.call(name, ...)`) reaching a tool without approval when the policy is `require_approval` or `deny` — owned by Task 4.
2. A plugin dependency cycle making `reload_all` drop or double-reload a plugin — owned by Tasks 6 and 7.
3. A dependency failing to reload while its dependents still need a deterministic outcome and a visible failure — owned by Task 7.
4. Code Mode reporting enabled on a very large output, duplicating the payload in the structured result — owned by Task 5.
5. A hook whose child closes stdin early, silently treated as `Allow` instead of an I/O error — owned by Task 9.

---

## Phase 1: Code Mode execution policy and report

### Task 1: `DynamicCallPolicy`

**Files:**
- Modify: `crates/plugins/tools/phoenix-code-mode/src/lib.rs` (next to `CodeModeMode`, lines 14-42)
- Test: `crates/plugins/tools/phoenix-code-mode/src/lib.rs` (`mod tests`, line 124)

**Interfaces:**
- Consumes: nothing.
- Produces: `pub enum DynamicCallPolicy { Allow, RequireApproval, Deny }` with `pub fn parse(value: &str) -> Option<Self>`, `pub fn as_str(self) -> &'static str`, and `Default` returning `Allow`.

- [ ] **Step 1: Write the failing test**

Add to the existing `mod tests`:

```rust
#[test]
fn policies_round_trip() {
    for policy in [
        DynamicCallPolicy::Allow,
        DynamicCallPolicy::RequireApproval,
        DynamicCallPolicy::Deny,
    ] {
        assert_eq!(DynamicCallPolicy::parse(policy.as_str()), Some(policy));
    }
    assert_eq!(
        DynamicCallPolicy::parse(" Require-Approval "),
        Some(DynamicCallPolicy::RequireApproval)
    );
    assert_eq!(DynamicCallPolicy::parse("sometimes"), None);
    assert_eq!(DynamicCallPolicy::default(), DynamicCallPolicy::Allow);
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-code-mode policies_round_trip -j 1`
Expected: FAIL to compile with "cannot find type `DynamicCallPolicy`".

- [ ] **Step 3: Implement the enum**

In `lib.rs`, mirror the `CodeModeMode` shape: derive `Debug, Clone, Copy, PartialEq, Eq, Default` with `#[default] Allow`; `parse` trims, lowercases, and maps `-` to `_` before matching `allow`, `require_approval`, `deny`.

- [ ] **Step 4: Run the test to verify it passes**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-code-mode policies_round_trip -j 1`
Expected: PASS (1 test).

- [ ] **Step 5: Commit (only if this run is authorized to commit)**

```bash
git add crates/plugins/tools/phoenix-code-mode/src/lib.rs
git commit -m "feat(code-mode): add dynamic call policy"
```

---

### Task 2: `ExecutionReport` and `execute_with_report`

**Files:**
- Modify: `crates/plugins/tools/phoenix-code-mode/src/lib.rs` (`execute`, lines 84-108)
- Test: `crates/plugins/tools/phoenix-code-mode/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `ScriptScan` and `scan_script` from `crates/plugins/tools/phoenix-code-mode/src/scan.rs`.
- Produces:
  - `pub struct ExecutionReport { pub scan: ScriptScan, pub output_bytes: usize }`
  - `impl ExecutionReport { pub fn to_value(&self) -> serde_json::Value }` returning `{"scan": {"named_tools": [...], "dynamic_calls": bool, "call_count": n}, "output_bytes": n}`.
  - `pub async fn execute_with_report(code: String, callback: ToolCallback, config: &CodeModeConfig, cancellation: CancellationToken, dispatch: CancellationToken) -> Result<(String, ExecutionReport), String>`
  - `execute` keeps its exact current signature and delegates: `execute_with_report(...).await.map(|(output, _)| output)`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn a_report_counts_the_output_and_scans_the_program() {
    let config = CodeModeConfig::default();
    let callback = std::sync::Arc::new(|_, _| {
        Box::pin(async { Ok(serde_json::Value::Null) })
    });
    let result = crate::execute_with_report(
        "async function run() { return 'hello'; }".into(),
        callback,
        &config,
        tokio_util::sync::CancellationToken::new(),
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert!(result.is_ok());
    if let Ok((output, report)) = result {
        assert_eq!(report.output_bytes, output.len());
        assert_eq!(report.scan.call_count, 0);
        assert!(!report.scan.dynamic_calls);
        assert_eq!(
            report.to_value()["output_bytes"],
            serde_json::json!(output.len())
        );
    }
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-code-mode a_report_counts -j 1`
Expected: FAIL to compile with "cannot find function `execute_with_report`".

- [ ] **Step 3: Implement the report**

Move the current `execute` body into `execute_with_report`: keep the `max_code_bytes` check first, then `let scan = scan::scan_script(&code);`, then the same `javascript::execute(...)` call, then `let output_bytes = output.len(); Ok((output, ExecutionReport { scan, output_bytes }))`. `execute` becomes the one-line delegation above. `to_value` builds the JSON object from the public `ScriptScan` fields.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-code-mode -j 1`
Expected: PASS (all tests, including the pre-existing limit test).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-code-mode/src/lib.rs
git commit -m "feat(code-mode): add execution report"
```

---

### Task 3: Plumb the two settings through configuration

**Files:**
- Modify: `crates/plugins/tools/phoenix-code-mode/src/lib.rs` (`CodeModeConfig`, lines 44-73)
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (`CodeModeSettings`, line 5501; validation, lines 1995-2025)
- Modify: `crates/hosts/phoenix-host-composition/src/lib.rs` (`code_mode_config`, lines 219-233)
- Modify: `crates/plugins/tools/phoenix-tools/src/lib.rs` (the `pub use` that already exposes `CodeModeMode`/`CodeModeConfig`)
- Test: existing `mod tests` in `phoenix-config/src/lib.rs` and `phoenix-host-composition/src/lib.rs`

**Interfaces:**
- Consumes: `DynamicCallPolicy` from Task 1.
- Produces:
  - `CodeModeConfig` gains `pub dynamic_call_policy: DynamicCallPolicy` and `pub report: bool`; `Default` is `Allow` and `false`.
  - `CodeModeSettings` gains `#[serde(default = "default_code_mode_dynamic_call_policy")] pub dynamic_call_policy: String` and `#[serde(default)] pub report: bool`; the default function returns `"allow"`.
  - `phoenix_tools::DynamicCallPolicy` re-export.
  - `code_mode_config(config: &Config) -> Result<phoenix_tools::CodeModeConfig, String>` maps the string with `DynamicCallPolicy::parse` and rejects unknown values.

- [ ] **Step 1: Write the failing tests**

In `phoenix-config/src/lib.rs` tests:

```rust
#[test]
fn code_mode_settings_default_to_allow_without_a_report() {
    let settings = CodeModeSettings::default();
    assert_eq!(settings.dynamic_call_policy, "allow");
    assert!(!settings.report);
}

#[test]
fn an_unknown_dynamic_call_policy_is_rejected() {
    let mut config = Config::default();
    config.code_mode.dynamic_call_policy = "sometimes".into();
    let issues = config.validate();
    assert!(issues.iter().any(|issue| issue.path == "code_mode.dynamic_call_policy"));
}
```

Adjust the issue accessor (`path`) to the type `validate` actually returns in this crate; reuse the existing helper if one exists.

In `phoenix-host-composition/src/lib.rs` tests:

```rust
#[test]
fn code_mode_config_maps_the_policy() {
    let mut config = Config::default();
    let default = code_mode_config(&config);
    assert!(default.is_ok());
    if let Ok(mapped) = default {
        assert_eq!(mapped.dynamic_call_policy, phoenix_code_mode::DynamicCallPolicy::Allow);
        assert!(!mapped.report);
    }
    config.code_mode.dynamic_call_policy = "deny".into();
    config.code_mode.report = true;
    if let Ok(mapped) = code_mode_config(&config) {
        assert_eq!(mapped.dynamic_call_policy, phoenix_code_mode::DynamicCallPolicy::Deny);
        assert!(mapped.report);
    }
    config.code_mode.dynamic_call_policy = "sometimes".into();
    assert!(code_mode_config(&config).is_err());
}
```

If `phoenix_code_mode` is not a direct dependency of the test crate, compare against `phoenix_tools::DynamicCallPolicy` instead.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config code_mode -j 1`
Expected: FAIL to compile (no `dynamic_call_policy` field).

- [ ] **Step 3: Implement**

Add the two fields to `CodeModeConfig` and its `Default`. Add the two fields and default function to `CodeModeSettings`. In `Config::validate`, next to the existing `code_mode.mode` check, push the same issue type when the trimmed value is not one of `allow`, `require_approval`, `deny`. In `code_mode_config`, parse the string and return an error naming the field and the accepted values. Extend the existing re-export.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config code_mode -j 1`
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-host-composition code_mode -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-code-mode/src/lib.rs crates/kernel/phoenix-config/src/lib.rs crates/hosts/phoenix-host-composition/src/lib.rs crates/plugins/tools/phoenix-tools/src/lib.rs
git commit -m "feat(code-mode): configure dynamic call policy and report"
```

---

### Task 4: Enforce the policy before a program runs

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/src/code_mode.rs` (`run_program`, lines 141-209)
- Test: `crates/plugins/tools/phoenix-tools/src/code_mode.rs` (`mod tests`, line 227)

**Interfaces:**
- Consumes: `DynamicCallPolicy`, `ScriptScan`, `scan_script`.
- Produces: `pub(crate) fn dynamic_call_decision(policy: DynamicCallPolicy, scan: &ScriptScan, approved_once: bool) -> Result<(), String>`.
- Rule table:
  - `Allow` → always `Ok`.
  - `Deny` → `Err` when `scan.dynamic_calls`, regardless of approval.
  - `RequireApproval` → `Err` when `scan.dynamic_calls && !approved_once`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn the_dynamic_call_policy_decides_before_running() {
    use phoenix_code_mode::DynamicCallPolicy;
    let dynamic = ScriptScan { dynamic_calls: true, call_count: 1, ..Default::default() };
    let literal = ScriptScan {
        named_tools: std::collections::BTreeSet::from(["exec".to_string()]),
        call_count: 1,
        ..Default::default()
    };
    assert!(dynamic_call_decision(DynamicCallPolicy::Allow, &dynamic, false).is_ok());
    assert!(dynamic_call_decision(DynamicCallPolicy::Deny, &dynamic, true).is_err());
    assert!(dynamic_call_decision(DynamicCallPolicy::RequireApproval, &dynamic, false).is_err());
    assert!(dynamic_call_decision(DynamicCallPolicy::RequireApproval, &dynamic, true).is_ok());
    assert!(dynamic_call_decision(DynamicCallPolicy::Deny, &literal, false).is_ok());
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode the_dynamic_call_policy -j 1`
Expected: FAIL to compile (no `dynamic_call_decision`).

- [ ] **Step 3: Implement**

Write the pure function with the rule table above; error messages name the setting and the fix, e.g. `"the program computes tool names dynamically, which code_mode.dynamic_call_policy = deny forbids; call tools by literal name"`. In `run_program`, immediately after `let scan = scan_script(code);`, call it with `config.dynamic_call_policy` and `approval == ApprovalState::ApprovedOnce`; on `Err` return `ToolOutput::error` before any callback or dispatch token is built.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode code_mode -j 1`
Expected: PASS (the new test plus the existing catalogue/value tests).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-tools/src/code_mode.rs
git commit -m "feat(tools): enforce code mode dynamic call policy"
```

---

### Task 5: Opt-in structured report

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/src/code_mode.rs` (`run_program`)
- Test: `crates/plugins/tools/phoenix-tools/src/code_mode.rs` (`mod tests`)

**Interfaces:**
- Consumes: `execute_with_report` and `ExecutionReport` from Task 2; `config.report` from Task 3.
- Produces: `fn output_with_report(output: String, report: &ExecutionReport, enabled: bool) -> ToolOutput` (private). When `enabled`, the output's `structured` is exactly `report.to_value()`; otherwise `structured` is `None`. The report never contains the output text.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn the_report_is_metadata_only_and_opt_in() {
    let report = phoenix_code_mode::ExecutionReport {
        scan: ScriptScan::default(),
        output_bytes: 2,
    };
    let plain = output_with_report("42".into(), &report, false);
    assert!(plain.structured.is_none());
    assert_eq!(plain.content, "42");
    let reported = output_with_report("42".into(), &report, true);
    assert_eq!(reported.structured, Some(report.to_value()));
    assert_eq!(reported.content, "42");
}
```

The report carries only the scan metadata and `output_bytes` (Task 2 pins `to_value`), so the structured result never duplicates the output text.

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode the_report_is_metadata -j 1`
Expected: FAIL to compile (no `output_with_report`).

- [ ] **Step 3: Implement**

In `run_program`, replace `phoenix_code_mode::execute(...)` with `execute_with_report(...)`, then:

```rust
match execute_with_report(code.to_string(), callback, config, cancellation, dispatch.clone()).await {
    Ok((output, report)) => output_with_report(output, &report, config.report),
    Err(error) => ToolOutput::error(error),
}
```

`output_with_report` calls `ToolOutput::ok(output)` and applies `.with_structured(report.to_value())` only when enabled.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode code_mode -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-tools/src/code_mode.rs
git commit -m "feat(tools): expose code mode execution report"
```

---

## Phase 2: Dependency-ordered plugin reload

### Task 6: Pure dependency order

**Files:**
- Create: `crates/kernel/phoenix-plugins/src/reload_order.rs`
- Modify: `crates/kernel/phoenix-plugins/src/lib.rs` (add `pub mod reload_order;` and re-export next to `plugin_reload`, lines 56-63)
- Test: `#[cfg(test)] mod tests` inside `reload_order.rs`

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `pub fn dependency_order(ids: &[String], dependencies: &BTreeMap<String, Vec<String>>) -> Result<Vec<String>, OrderError>`
  - `#[derive(Debug, thiserror::Error, PartialEq, Eq)] pub enum OrderError { #[error("the plugin dependency graph has a cycle through `{0}`")] Cycle(String) }`
  - Determinism: every id appears exactly once; dependencies absent from `ids` are ignored; among ready ids the lexicographically smallest goes first.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_chain_orders_dependencies_first() {
    let ids = vec!["c".to_string(), "b".to_string(), "a".to_string()];
    let dependencies = BTreeMap::from([
        ("b".to_string(), vec!["a".to_string()]),
        ("c".to_string(), vec!["b".to_string()]),
    ]);
    assert_eq!(dependency_order(&ids, &dependencies), Ok(vec!["a".into(), "b".into(), "c".into()]));
}

#[test]
fn unknown_dependencies_are_ignored() {
    let ids = vec!["a".to_string()];
    let dependencies = BTreeMap::from([("a".to_string(), vec!["not-installed".to_string()])]);
    assert_eq!(dependency_order(&ids, &dependencies), Ok(vec!["a".into()]));
}

#[test]
fn a_cycle_is_reported_with_a_member() {
    let ids = vec!["a".to_string(), "b".to_string()];
    let dependencies = BTreeMap::from([
        ("a".to_string(), vec!["b".to_string()]),
        ("b".to_string(), vec!["a".to_string()]),
    ]);
    assert_eq!(dependency_order(&ids, &dependencies), Err(OrderError::Cycle("a".into())));
}

#[test]
fn ties_are_lexicographic() {
    let ids = vec!["z".to_string(), "a".to_string()];
    assert_eq!(dependency_order(&ids, &BTreeMap::new()), Ok(vec!["a".into(), "z".into()]));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins reload_order -j 1`
Expected: FAIL to compile (module does not exist).

- [ ] **Step 3: Implement**

Kahn's algorithm over a `BTreeMap<String, usize>` in-degree and `BTreeMap<String, BTreeSet<String>>` dependents, with a `BTreeSet<String>` ready queue. After the loop, if the ordered length differs from the deduplicated id count, return `OrderError::Cycle` with the smallest remaining id. No `unwrap`/`expect` on map lookups: use `entry`/`get_mut` with explicit handling.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins reload_order -j 1`
Expected: PASS (4 tests).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/kernel/phoenix-plugins/src/reload_order.rs crates/kernel/phoenix-plugins/src/lib.rs
git commit -m "feat(plugins): add dependency ordering for reloads"
```

---

### Task 7: `reload_all` follows dependency order

**Files:**
- Modify: `crates/kernel/phoenix-plugins/src/plugin_reload.rs` (`reload_all`, lines 518-532; add `reload_order` and `all_plugin_ids` in the same `impl`)
- Test: `crates/kernel/phoenix-plugins/src/plugin_reload.rs` (`mod tests`, line 545)

**Interfaces:**
- Consumes: `dependency_order` and `OrderError` from Task 6; `PluginLayer::manifest()` (line 230).
- Produces:
  - `fn all_plugin_ids(&self) -> Vec<String>` — the existing discover + live, sorted and deduplicated.
  - `pub fn reload_order(&self) -> Result<Vec<String>, OrderError>` — builds the dependency map from live layers' `manifest().dependencies`, filtered to ids in `all_plugin_ids()`, then calls `dependency_order`.
  - `reload_all` uses `reload_order`; on `Err` it emits `tracing::warn!(event = "plugin.reload.order_fallback", reason = %error)` and reloads in the previous sorted order. Every id still gets exactly one outcome.

- [ ] **Step 1: Write the failing tests**

Reuse the existing `write_plugin` helper and external-manifest fixture in this module's tests. Add a recording loader:

```rust
#[test]
fn dependencies_reload_before_dependents() {
    // Two external plugin trees, `a` and `b`; b's manifest declares
    // `dependencies = ["a"]`. The loader records each id it is asked to load.
    // ... build tempdir, write_plugin(root, "a", MANIFEST_A),
    //     write_plugin(root, "b", MANIFEST_B_WITH_DEPENDENCY) ...
    // let loaded = Arc::new(Mutex::new(Vec::new()));
    // let loader = Arc::new(FnPluginLoader::new(move |id, dir| {
    //     loaded.lock().map_err(|_| "lock poisoned")?.push(id.to_string());
    //     load_external_fixture(id, dir)
    // }));
    // let reloader = PluginReloader::new(root.path(), loader);
    // let outcomes = reloader.reload_all();
    // assert_eq!(outcomes.keys().cloned().collect::<Vec<_>>(), vec!["a".to_string(), "b".to_string()]);
    // assert!(loaded now starts with "a" then "b");
}

#[test]
fn a_cycle_still_reloads_every_plugin() {
    // `a` depends on `b` and `b` on `a`; reload_all must return both ids, each Ok.
}
```

Write both tests concretely against the module's existing fixture constants and helpers rather than the sketch comments; no `unwrap()` on the loader lock in the recording closure if the crate's test conventions forbid it (map the poison error to a `String`).

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins dependencies_reload_before_dependents -j 1`
Expected: FAIL (recorded order is `["b", "a"]` because `reload_all` sorts ids).

- [ ] **Step 3: Implement**

Extract `all_plugin_ids` from the current `reload_all` body, add `reload_order`, and rewrite `reload_all` as:

```rust
pub fn reload_all(&self) -> BTreeMap<String, Result<ReloadOutcome, ReloadError>> {
    let ids = match self.reload_order() {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(event = "plugin.reload.order_fallback", reason = %error);
            self.all_plugin_ids()
        }
    };
    ids.into_iter().map(|id| { let outcome = self.reload(&id); (id, outcome) }).collect()
}
```

Hold the state lock only to collect manifests in `reload_order`; never call `reload` while holding it.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins plugin_reload -j 1`
Expected: PASS (the two new tests plus the existing reload tests).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/kernel/phoenix-plugins/src/plugin_reload.rs
git commit -m "feat(plugins): reload dependencies before dependents"
```

---

### Task 8: Registry status snapshot

**Files:**
- Modify: `crates/kernel/phoenix-plugins/src/plugin_reload.rs` (add `published_layer_count`)
- Modify: `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs`
- Test: `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs` (`mod tests`, line ~176)

**Interfaces:**
- Consumes: `PluginRegistryHandle::{live_ids, latest_event}` and the reloader's layer map.
- Produces:
  - `impl PluginReloader { pub fn published_layer_count(&self) -> usize }` — number of published layers, including non-live versions.
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct RegistryStatus { pub live_ids: Vec<String>, pub published_layers: usize, pub latest_event: Option<RegistryEvent> }`
  - `impl PluginRegistryHandle { pub fn status(&self) -> RegistryStatus }`

- [ ] **Step 1: Write the failing test**

Using the handle test fixture already in this module (reloader over a tempdir with `FnPluginLoader`):

```rust
#[test]
fn the_status_follows_publishes() {
    // let handle = PluginRegistryHandle::new(Arc::new(reloader));
    let before = handle.status();
    assert!(before.live_ids.is_empty());
    assert_eq!(before.published_layers, 0);
    assert_eq!(before.latest_event, None);
    let event = handle.reload("a");
    assert!(event.is_ok());
    let after = handle.status();
    assert_eq!(after.live_ids, vec!["a".to_string()]);
    assert_eq!(after.published_layers, 1);
    assert_eq!(after.latest_event, Some(RegistryEvent::Added { plugin_id: "a".into() }));
}
```

Adapt the plugin id and fixture to the module's existing helper.

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins the_status_follows_publishes -j 1`
Expected: FAIL to compile (no `status`).

- [ ] **Step 3: Implement**

Add `published_layer_count` reading the reloader state's `layers.len()` under the existing lock (poison recovery via `unwrap_or_else(|error| error.into_inner())`, matching the file). Add `RegistryStatus` and `PluginRegistryHandle::status` composing the three existing accessors.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins plugin_registry_handle -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/kernel/phoenix-plugins/src/plugin_reload.rs crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs
git commit -m "feat(plugins): expose registry status"
```

---

## Phase 3: Hook execution is not silently lossy

### Task 9: Propagate stdin and payload errors

**Files:**
- Modify: `crates/plugins/governance/phoenix-hooks/src/lib.rs` (`run_hook`, lines 211-259)
- Test: `crates/plugins/governance/phoenix-hooks/src/lib.rs` (`mod tests`, line ~340)

**Interfaces:**
- Consumes: `HookError`, `HookConfig`, `HookDecision`.
- Produces:
  - `HookError` gains `#[error("hook payload could not be serialized: {0}")] Payload(String)`.
  - `fn write_payload(stdin: &mut impl Write, payload: &serde_json::Value) -> Result<(), HookError>`.
  - `run_hook` uses it instead of `unwrap_or_default()` and `let _ = stdin.write_all(...)`.

- [ ] **Step 1: Write the failing test**

```rust
struct FailingWriter;

impl std::io::Write for FailingWriter {
    fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "closed"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_closed_pipe_is_reported() {
    let result = write_payload(&mut FailingWriter, &serde_json::json!({"event": "pre_tool_use"}));
    assert!(matches!(result, Err(HookError::Io(_))));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-hooks a_closed_pipe_is_reported -j 1`
Expected: FAIL to compile (no `write_payload`).

- [ ] **Step 3: Implement**

```rust
fn write_payload(stdin: &mut impl Write, payload: &serde_json::Value) -> Result<(), HookError> {
    let body = serde_json::to_vec(payload).map_err(|error| HookError::Payload(error.to_string()))?;
    stdin.write_all(&body)?;
    stdin.flush()?;
    Ok(())
}
```

In `run_hook`, call it on the child stdin. On `Err`, clean up deterministically before returning the original error: `if let Err(kill_error) = child.kill() { tracing::warn!(%kill_error, "hook child could not be killed after a stdin failure"); }` and the same for `child.wait()`. Return the original error.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-hooks -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/governance/phoenix-hooks/src/lib.rs
git commit -m "fix(hooks): propagate stdin and payload errors"
```

---

### Task 10: Capture hook stderr in the failure decision

**Files:**
- Modify: `crates/plugins/governance/phoenix-hooks/src/lib.rs` (`run_hook`, lines 219-249)
- Test: `crates/plugins/governance/phoenix-hooks/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `HookDecision::Failed`.
- Produces: the `Failed` message includes the trimmed stderr when non-empty: `hook `{command}` exited with {code}: {stderr}`. stderr is `Stdio::piped()` instead of `Stdio::null()`.

- [ ] **Step 1: Write the failing test**

```rust
#[cfg(windows)]
#[test]
fn a_failing_hook_reports_its_stderr() {
    let hook = HookConfig {
        event: HookEvent::PreToolUse,
        command: "cmd".into(),
        args: vec!["/C".into(), "echo boom 1>&2 & exit 1".into()],
        tools: Vec::new(),
        blocking: false,
        timeout_ms: 5_000,
    };
    let decision = run_hook(&hook, &["cmd".to_string()], &serde_json::json!({}));
    assert!(matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("boom")));
}

#[cfg(unix)]
#[test]
fn a_failing_hook_reports_its_stderr() {
    let hook = HookConfig {
        event: HookEvent::PreToolUse,
        command: "sh".into(),
        args: vec!["-c".into(), "echo boom >&2; exit 1".into()],
        tools: Vec::new(),
        blocking: false,
        timeout_ms: 5_000,
    };
    let decision = run_hook(&hook, &["sh".to_string()], &serde_json::json!({}));
    assert!(matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("boom")));
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-hooks a_failing_hook_reports_its_stderr -j 1`
Expected: FAIL (message contains the exit code but not `boom`, because stderr is nulled).

- [ ] **Step 3: Implement**

Pipe stderr, take it before waiting, read it to end next to stdout, and format the `Failed` message with the trimmed stderr when it is non-empty. Keep the existing behavior when stderr is empty.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-hooks -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/governance/phoenix-hooks/src/lib.rs
git commit -m "fix(hooks): report stderr when a hook fails"
```

---

## Final Verification

Run after the last task of whichever phase is in scope. All commands use `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`.

```powershell
cargo test -p phoenix-code-mode -j 1
cargo test -p phoenix-tools --features code-mode -j 1
cargo test -p phoenix-plugins -j 1
cargo test -p phoenix-config -j 1
cargo test -p phoenix-host-composition -j 1
cargo test -p phoenix-hooks -j 1
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```

`CARGO_BUILD_WARNINGS=deny` is Cargo's warning-denial setting: it applies to workspace crates while dependency lints stay capped. `cargo rustc` is package/target scoped and does not accept `--workspace`, so the workspace `cargo check` above is the supported warning-denying rustc gate.

Report each command with its exit code. A partial run is never reported as a full build. No test in this plan needs the database; if one starts to, use the isolated external SurrealDB test service via `powershell/tests/Run-IsolatedDbTests.ps1` instead of embedded storage.

## Follow-on Plans

Not part of this plan; each is its own independent plan per the Program Map:

1. **Runtime configuration consumption** (`crates/kernel/phoenix-config/src/runtime_config/`): the coordinator and watcher already exist; the remaining work is consuming `RuntimeConfig` sections in host services.
2. **Skills and MCP dynamic capability** (`crates/plugins/tools/phoenix-skills/`, `phoenix-mcp/`): activation scoring, grants and costs for runtime-discovered capabilities.
3. **Evolution promotion pipeline** (`crates/plugins/learning/phoenix-evolution/`): `metacompiler`, `skill_evolution/{pipeline,promotion,safety}.rs`, and the promotion gate as one end-to-end plan.
4. **Declarative plugins and recipes** (`phoenix-plugins/src/{registry,declarative}.rs`, `phoenix-recipes/`): manifest-defined tools and runtime workflows.
