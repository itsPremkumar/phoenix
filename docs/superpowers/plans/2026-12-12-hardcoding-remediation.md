# Hardcoding Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the genuine hardcoding drift found in the audit and leave `powershell/qa/gates/check-endpoint-drift.ps1` clean, without touching intentional constants.

**Architecture:** Approach A - targeted fixes. Ports resolve through the existing `phoenix_config::ports` authority; shared defaults get one definition; `.phoenix` literals use `PROJECT_DIR` where the crate already depends on `phoenix-config`; gate findings in fixtures are either derived from config or allowlisted as exact reviewed `(file, literal)` pairs.

**Tech Stack:** Rust (workspace, pinned 1.99.1), PowerShell 5+/7+, Node/Bun (frontend, seed scripts).

**Spec:** `docs/superpowers/specs/2026-12-12-hardcoding-remediation-design.md`

## Global Constraints

- External SurrealDB only. Never add `kv-mem`, `kv-surrealkv`, `embedded-db` or any embedded engine.
- No `#[allow]`, `#[expect]`, `unsafe`, `unwrap`/`expect` in new production code, no skipped or weakened tests.
- All Cargo commands: `$env:CARGO_TARGET_DIR='C:\phx-t'`, `-j 1`, one command at a time.
- Do not edit `phoenix.toml`, `.env` or `operator.toml` - they are operator-owned.
- Never allowlist a directory in the hardcode gate; only exact files or exact `(file, literal)` pairs.
- Keep each task's diff to the files it lists. No drive-by refactors.

## Review Focus

- A port default that silently changes which SurrealDB an installation talks to (`store.rs` fallback) - the test must pin the authority value, not 8000.
- Allowlist edits that would hide a *new* literal in the same file - always use `(file, literal)` pairs for test fixtures.
- Path constants whose meaning differs (`CONFIG_DIR_NAME` = `.phoenix/agent` vs `PROJECT_DIR` = `.phoenix`) - use the project-dir constant only for project-root paths.
- PowerShell string interpolation edge cases (`$surrealAuthority` inside double quotes, `:` after a variable).
- Format-string capture of a Rust `const` (`{PROJECT_DIR}`) must compile on the pinned toolchain.

---

### Task 1: SurrealDB port fallback comes from the ports authority

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs:420` and the test at `crates/hosts/phoenix-cli/src/server/store.rs:877`

**Interfaces:**
- Consumes: `phoenix_config::ports::surreal_port() -> u16`
- Produces: `fn loopback_bind(endpoint: &str) -> Option<String>` - unchanged signature; the default port now follows the authority.

- [ ] **Step 1: Update the existing test to pin the authority value**

In `store.rs` test `loopback_binds_cover_localhost_ipv6_and_the_default_port` (line ~877), replace any assertion of the literal `8000` with:

```rust
let expected = format!("127.0.0.1:{}", phoenix_config::ports::surreal_port());
assert_eq!(loopback_bind("ws://127.0.0.1"), Some(expected));
```

- [ ] **Step 2: Run the test**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli loopback_binds_cover_localhost_ipv6_and_the_default_port -j 1`
Expected: PASS both before and after the code change, because the authority's default is currently 8000. That is fine: the contract being pinned is "the fallback equals the authority", not the number itself. The code change in Step 3 is what removes the second source of truth; do not add an env-var test (ports are cached in a `OnceLock`, so a post-load env change cannot be observed reliably in-process).

- [ ] **Step 3: Implement**

In `loopback_bind` (line ~420):

```rust
Some(format!(
    "{host}:{}",
    port.unwrap_or_else(phoenix_config::ports::surreal_port)
))
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `cargo test -p phoenix-cli loopback_binds_cover_localhost_ipv6_and_the_default_port -j 1`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/hosts/phoenix-cli/src/server/store.rs
git commit -m "fix(cli): resolve the loopback Surreal port from the ports authority"
```

---

### Task 2: One `DEFAULT_CONTEXT_LIMIT` definition

**Files:**
- Modify: `crates/contracts/phoenix-provider-contracts/src/canonical/models_dev.rs:9`

**Interfaces:**
- Consumes: `crate::model::DEFAULT_CONTEXT_LIMIT: usize` (already public, value `128_000`).
- Produces: nothing new; the private duplicate disappears.

- [ ] **Step 1: Confirm the duplicate**

Run: `rg -n "DEFAULT_CONTEXT_LIMIT" crates/contracts/phoenix-provider-contracts/src`
Expected: definitions in `model.rs:11` and `canonical/models_dev.rs:9`, uses in `context_limit.rs`.

- [ ] **Step 2: Replace the private constant with an import**

In `models_dev.rs` delete `const DEFAULT_CONTEXT_LIMIT: usize = 128_000;` and add `use crate::model::DEFAULT_CONTEXT_LIMIT;` to the file's imports (keep the `u64_to_usize` helper use unchanged).

- [ ] **Step 3: Run the crate tests**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-provider-contracts -j 1`
Expected: PASS with the same test count as before the change.

- [ ] **Step 4: Commit**

```bash
git add crates/contracts/phoenix-provider-contracts/src/canonical/models_dev.rs
git commit -m "refactor(provider-contracts): reuse the single DEFAULT_CONTEXT_LIMIT"
```

---

### Task 3: `.phoenix` project-dir literals use `PROJECT_DIR` in phoenix-cli

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/cognitive/recipe.rs:154`
- Modify: `crates/hosts/phoenix-cli/src/cognitive/skills.rs:12`
- Modify: `crates/hosts/phoenix-cli/src/cognitive/learn.rs:15`
- Modify: `crates/hosts/phoenix-cli/src/cognitive/letta.rs:167,221`
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs:3066`

**Interfaces:**
- Consumes: `phoenix_config::model_config::locator::PROJECT_DIR: &str` (`".phoenix"`, already `pub`).
- Produces: no signature changes.

- [ ] **Step 1: Replace each literal**

```rust
// recipe.rs
None => std::path::PathBuf::from(phoenix_config::model_config::locator::PROJECT_DIR)
    .join("recipes"),

// skills.rs and learn.rs
.map(|root| root.join(phoenix_config::model_config::locator::PROJECT_DIR).join("skills"));

// serve.rs
.map(|root| root.join(phoenix_config::model_config::locator::PROJECT_DIR).join("skills")),

// letta.rs (user-facing messages)
println!("no custom commands; look in .commands/ and ~/{PROJECT_DIR}/commands/");
println!("no mods; look in {PROJECT_DIR}/mods/ and ~/{PROJECT_DIR}/mods/");
```

Add `use phoenix_config::model_config::locator::PROJECT_DIR;` to each file and use the bare name (adjust the letta message paths so they match the current text exactly: `.commands/` stays, `~/.phoenix/commands/` becomes `~/{PROJECT_DIR}/commands/`).

- [ ] **Step 2: Verify no literal remains in the touched files**

Run: `rg -n "\.phoenix" crates/hosts/phoenix-cli/src/cognitive/recipe.rs crates/hosts/phoenix-cli/src/cognitive/skills.rs crates/hosts/phoenix-cli/src/cognitive/learn.rs crates/hosts/phoenix-cli/src/cognitive/letta.rs crates/hosts/phoenix-cli/src/server/serve.rs`
Expected: only comments or the `PROJECT_DIR` import lines.

- [ ] **Step 3: Run the CLI tests**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli -j 1`
Expected: PASS, same count as before.

- [ ] **Step 4: Commit**

```bash
git add crates/hosts/phoenix-cli/src
git commit -m "refactor(cli): use PROJECT_DIR for .phoenix paths"
```

---

### Task 4: `.phoenix` fallback uses `PROJECT_DIR` in supervisor and host composition

**Files:**
- Modify: `crates/hosts/phoenix-supervisor/src/state.rs:81`
- Modify: `crates/hosts/phoenix-host-composition/src/lib.rs:29,152`

**Interfaces:**
- Consumes: `phoenix_config::model_config::locator::PROJECT_DIR` (both crates already depend on `phoenix-config`).
- Produces: no signature changes.

- [ ] **Step 1: Replace the literals**

```rust
// state.rs last-resort state dir
PathBuf::from(PROJECT_DIR)

// host-composition lib.rs
std::path::PathBuf::from(PROJECT_DIR).join("plugins")
root.join(PROJECT_DIR).join("outputs")
```

- [ ] **Step 2: Run the crate tests**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-supervisor -p phoenix-host-composition -j 1`
Expected: PASS, same counts as before.

- [ ] **Step 3: Commit**

```bash
git add crates/hosts/phoenix-supervisor/src/state.rs crates/hosts/phoenix-host-composition/src/lib.rs
git commit -m "refactor(hosts): use PROJECT_DIR for .phoenix paths"
```

---

### Task 5: Seed script derives the API base from the endpoints authority

**Files:**
- Modify: `seed/scripts/seed-messages-demo.mjs:16`

**Interfaces:**
- Consumes: `config/endpoints.json` (`host`, `phoenix`), `PHOENIX_API_URL` env override.
- Produces: `BASE` unchanged in shape (`http://host:port/api`).

- [ ] **Step 1: Implement the resolver**

```js
import { readFileSync } from "node:fs";

function defaultApiBase() {
  try {
    const raw = readFileSync(new URL("../../config/endpoints.json", import.meta.url), "utf8");
    const endpoints = JSON.parse(raw);
    return `http://${endpoints.host ?? "127.0.0.1"}:${endpoints.phoenix ?? 8181}/api`;
  } catch {
    return "http://127.0.0.1:8181/api";
  }
}

const BASE = (process.env.PHOENIX_API_URL || defaultApiBase()).replace(/\/$/, "");
```

Keep the existing header comment accurate (update "default http://127.0.0.1:8181/api" to "default from config/endpoints.json").

- [ ] **Step 2: Syntax check**

Run: `node --check seed/scripts/seed-messages-demo.mjs`
Expected: exit 0.

- [ ] **Step 3: Commit**

```bash
git add seed/scripts/seed-messages-demo.mjs
git commit -m "fix(seed): derive the demo API base from endpoints.json"
```

---

### Task 6: PowerShell Surreal tests derive the port

**Files:**
- Modify: `powershell/tests/Phoenix.Surreal.Tests.ps1:29,31`

**Interfaces:**
- Consumes: `$surrealAuthority` (already defined at line 26 as `"$($script:PhoenixHost):$($script:SurrealPort)"`).
- Produces: no script API changes.

- [ ] **Step 1: Replace the literals**

```powershell
Assert-Equal (ConvertTo-SurrealHttpEndpoint -Endpoint "ws://$surrealAuthority") "http://$surrealAuthority" 'ws endpoint becomes http'
Assert-Equal (ConvertTo-SurrealHttpEndpoint -Endpoint "http://$surrealAuthority/some/path?q=1#frag") "http://$surrealAuthority" 'path, query and fragment are cleared'
```

- [ ] **Step 2: Run the test script**

Run: `powershell -ExecutionPolicy Bypass -NoProfile -File powershell/tests/Phoenix.Surreal.Tests.ps1`
Expected: all `ok - ...` lines, exit 0.

- [ ] **Step 3: Commit**

```bash
git add powershell/tests/Phoenix.Surreal.Tests.ps1
git commit -m "test(powershell): derive the Surreal port in the endpoint tests"
```

---

### Task 7: Gate self-test reads the pinned SurrealDB version

**Files:**
- Modify: `tests/qa-gates/gate_self_test.ps1:181` (stub text)

**Interfaces:**
- Consumes: `config/versions.json` `.surrealdb`.
- Produces: the stub reports the pinned version, preserving the test's behavior.

- [ ] **Step 1: Load the pin before the stub text is built**

```powershell
$pinnedSurreal = (Get-Content -LiteralPath (Join-Path $repo 'config/versions.json') -Raw | ConvertFrom-Json).surrealdb
$stubText = @"
if (`$args -contains '--version') { '$pinnedSurreal'; exit 0 }
"@
```

(Keep the rest of the stub body; the existing here-string switches from single-quoted to expandable only for this line - if the whole stub must stay single-quoted, build it with a placeholder and `.Replace('__SURREAL_VERSION__', $pinnedSurreal)`.)

- [ ] **Step 2: Run the gate self-test**

Run: `powershell -ExecutionPolicy Bypass -NoProfile -File tests/qa-gates/gate_self_test.ps1`
Expected: PASS (exit 0) with the same assertions as before.

- [ ] **Step 3: Commit**

```bash
git add tests/qa-gates/gate_self_test.ps1
git commit -m "test(qa): read the SurrealDB version pin in the gate self-test"
```

---

### Task 8: Reviewed allowlists for the vendored asset and owner-scope fixtures

**Files:**
- Modify: `powershell/qa/gates/check-endpoint-drift.ps1` (`tool-version` and `owner-scope` rules)

**Interfaces:**
- Consumes: the gate's `Allow` format (exact file string or `@{ File; Literal }`).
- Produces: a clean gate run.

- [ ] **Step 1: Add the entries**

```powershell
# tool-version Allow:
'^assets/visualiser/assets/mermaid\.min\.js$', # vendored third-party minified asset

# owner-scope Allow:
@{ File = '^crates/hosts/phoenix-api/tests/bot_roster_reachability_integration\.rs$'; Literal = @('local-user') }, # test fixture
@{ File = '^tests/crates/phoenix-storage-surrealdb/schema_invariants\.rs$'; Literal = @('local-user') }, # test fixture
```

Do not add a directory wildcard and do not touch any other rule.

- [ ] **Step 2: Run the gate**

Run: `powershell -ExecutionPolicy Bypass -NoProfile -File powershell/qa/gates/check-endpoint-drift.ps1`
Expected: `Endpoint drift check: clean` (exit 0).

- [ ] **Step 3: Commit**

```bash
git add powershell/qa/gates/check-endpoint-drift.ps1
git commit -m "chore(qa): review-allowlist the vendored asset and owner-scope fixtures"
```

---

### Task 9 (separable): Frontend UI timings in one module

**Files:**
- Create: `frontend/src/lib/ui-timings.ts`
- Modify: `frontend/src/components/agent-ui/AgentToolBlocks.tsx`, `agent-ui/CodeBlock.tsx`, `agent-ui/SubagentCard.tsx`, `agent-ui/shared.tsx`, `ChatView.tsx`, `MessageItem.tsx`, `NetworkWaitBubbles.tsx`, `ToolGroup.tsx`, `SubagentList.tsx`, `sections/ExternalAlphaSection.tsx`, `sections/DelegatedWorkPanel.tsx`, `sections/GroupCoordinationPanel.tsx`, `sections/KanbanSection.tsx`, `sections/MemorySection.tsx`, `sections/PeerNetworkSection.tsx`, `sections/SystemSection.tsx`, `sections/UtilitiesSection.tsx`, `messages/RoomTranscript.tsx`, `messages/useMessagesWorkspace.ts`

**Interfaces:**
- Produces (exact names):

```ts
export const CLOCK_TICK_MS = 1_000;
export const COPY_FEEDBACK_MS = 2_000;
export const OBJECT_URL_LIFETIME_MS = 5_000;
export const POLL_LIST_MS = 5_000;
export const POLL_PEER_MS = 7_000;
export const POLL_MESSAGES_MS = 10_000;
export const POLL_SYSTEM_MS = 15_000;
export const TYPING_TIMEOUT_MS = 3_000;
export const FLASH_MS = 2_600;
export const COPIED_BADGE_MS = 1_500;
```

- [ ] **Step 1: Create the module with the constants above**

- [ ] **Step 2: Replace the literals**

Mapping: clock ticks (`setInterval(..., 1000)`) -> `CLOCK_TICK_MS`; copy/failure feedback (`2000`) -> `COPY_FEEDBACK_MS`; `URL.revokeObjectURL` timeouts (`5000`) -> `OBJECT_URL_LIFETIME_MS`; list/substrate polling (`5000`) -> `POLL_LIST_MS`; peer refresh (`7000`) -> `POLL_PEER_MS`; messages poll (`10000`) -> `POLL_MESSAGES_MS`; system probes (`15000`) -> `POLL_SYSTEM_MS`; typing indicator (`3000`) -> `TYPING_TIMEOUT_MS`; room flash (`2600`) -> `FLASH_MS`; copied badge (`1500`) -> `COPIED_BADGE_MS`.

- [ ] **Step 3: Verify no numeric literal remains at the listed sites**

Run: `rg -n "set(Interval|Timeout)\([^,]+, (1000|1500|2000|2600|3000|5000|7000|10000|15000)\)" frontend/src`
Expected: no matches.

- [ ] **Step 4: Typecheck and test**

Run (in `frontend/`): `bun run typecheck` then `bun test`
Expected: exit 0, same test count as before.

- [ ] **Step 5: Commit**

```bash
git add frontend/src/lib/ui-timings.ts frontend/src/components
git commit -m "refactor(frontend): name shared UI timing constants"
```

---

## Final verification (run after all tasks)

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo check --workspace --all-targets -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
cargo test -p phoenix-cli -p phoenix-provider-contracts -p phoenix-supervisor -p phoenix-host-composition -j 1
powershell -ExecutionPolicy Bypass -NoProfile -File powershell/qa/gates/check-endpoint-drift.ps1
powershell -ExecutionPolicy Bypass -NoProfile -File powershell/tests/Phoenix.Surreal.Tests.ps1
powershell -ExecutionPolicy Bypass -NoProfile -File tests/qa-gates/gate_self_test.ps1
cd frontend; bun run typecheck; bun test
```

Expected: every command exit 0; the drift gate prints `Endpoint drift check: clean`; test counts are stated in the PR description, not assumed.

## Proposed operator-file patch (not applied)

`phoenix.toml` is operator-owned. Proposed change for the operator:

```diff
 [database.surreal]
-endpoint = "ws://127.0.0.1:8000"
+endpoint = "ws://127.0.0.1:8000"   # or omit to inherit config/endpoints.json
```
