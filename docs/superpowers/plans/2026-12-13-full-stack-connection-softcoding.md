# Full-Stack Connection Soft-Coding Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every connection-related value in Phoenix - URLs, hosts, ports, database identity, credentials, versions and default paths - is defined once and resolved dynamically, across the frontend, the backend and the database layer.

**Architecture:** Three authorities already exist: `config/versions.json` (versions), `config/endpoints.json` (host/ports) and `config/providers.toml` + `config/models.toml` (catalog). `phoenix-surreal-engine` owns the database connection identity and is now the only crate that opens a SurrealDB client connection. The frontend already derives its API base from `window.location.origin` and receives the endpoint table from Vite, generated from `config/endpoints.json`. This plan closes the remaining literals, adds drift guards, and documents the exceptions that are intentional (OAuth callbacks, bootstrap installers, OS path probes).

**Tech Stack:** Rust 1.99.1 workspace, external SurrealDB 4.1.0, Axum, React 19 + Vite 6, PowerShell QA gates, Node scripts, GitHub Actions.

**Spec:** [`docs/user/CONFIGURATION.md`](../../user/CONFIGURATION.md) (authority map), [`docs/architecture/SURREALDB_ARCHITECTURE.md`](../../architecture/SURREALDB_ARCHITECTURE.md), [`docs/PROJECT_FACTS.json`](../../PROJECT_FACTS.json), [`docs/architecture/DATA_FLOW.md`](../../architecture/DATA_FLOW.md).

## Global Constraints

- No feature, route, plugin or test is removed to eliminate a literal.
- Intentional literals are recorded with a reason in
  `config/centralization-exceptions.json`; never silently allowlisted.
- SurrealDB remains external; no embedded engine.
- No new `unsafe`, lint suppression or production `unwrap()`/`expect()`.
- `C:\phx-t` and `-j 1` for cargo on this host.
- Secrets stay references; no value is printed.
- Live operator config is read-only.

## Review Focus

- A changed `config/endpoints.json` port must reach the frontend dev proxy, the supervisor, the sidecar and the tests.
- A changed `config/versions.json` version must reach the toolchain, Cargo pin, package manager and CI without a second edit.
- A remote database URL must still require `wss://` plus credentials after every refactor.
- The test store must never share a port or namespace with the production store.
- A removed literal must keep the same effective default (behavior-preserving).

---

## Analysis: what is soft-coded today

### Database layer

| Fact | Owner | State |
|---|---|---|
| Endpoint / namespace / database / credentials / tuning | `phoenix-surreal-engine` (`SurrealConfig`, `DatabaseSettings`, `ConnectionTuning`) | One owner; `validate()` runs before every open |
| Client connections | `SurrealEngine::connect_client` | The only client connect in the workspace (engine's own file) |
| Namespace/database defaults | `DEFAULT_NAMESPACE` / `DEFAULT_DATABASE` constants | Consumed by subagents; documented in `phoenix.toml.example` |
| Test namespace | `TEST_SURREAL_NAMESPACE` | Consumed by Letta tests |
| Test store port | `config/endpoints.json` `test_surreal` | Resolved by `Get-TestStorePort` |
| Schema | `phoenix-storage-schema/migrations` | Single migration authority |
| Server version | `config/versions.json` | Client pin asserted equal by a test |

### Backend

| Fact | Owner | State |
|---|---|---|
| Provider base URLs and key names | `config/providers.toml` | Catalog authority |
| Model facts | `config/models.toml` | Catalog authority |
| Timeouts, budgets, limits | `config/defaults/*.toml` + typed defaults | 201 documented defaults |
| Hosts and ports | `config/endpoints.json` | Read by Rust through the engine and scripts |
| Env overrides | `PHOENIX_*` names resolved in the loaders | Documented in the template |

### Frontend

| Fact | Owner | State |
|---|---|---|
| API base | `window.location.origin` | No production origin literal |
| Dev proxy target and dev port | `config/endpoints.json` read by `vite.config.ts` | Dynamic |
| Endpoint table | Vite `define __PHOENIX_ENDPOINTS__` from `config/endpoints.json` | Dynamic |
| Fallback table (`endpoints.ts`) | Hand-written copy | Guarded by `frontend/tests/unit/endpoint-authority.test.mjs` |
| Package manager pin | `frontend/package.json` `packageManager` | Single pin (no `engines.bun` duplicate) |

## Analysis: what still needs soft-coding

| # | Item | Where | Why it matters | Kind |
|---|---|---|---|---|
| 1 | ACP A2A agent-card URL `http://localhost:7421/` | `crates/plugins/protocols/phoenix-acp/src/core/mod.rs:376` | A topology value baked into the card served to peers | Real debt |
| 2 | Default attachment bucket `C:/phoenix-bucket` | `crates/platform/storage/phoenix-storage-attachments/src/bucket_store.rs:20` | Machine-specific default; env-overridable only | Real debt |
| 3 | Rust toolchain channel embeds `x86_64-pc-windows-msvc` | `rust-toolchain.toml:20` | Non-Windows hosts must override; the target is a host property | Portability |
| 4 | Stale `4.0.1` examples in version matching | `crates/hosts/phoenix-cli/src/server/store.rs:336-338,1138-1143` | Misleads readers about the current pin | Cosmetic drift |
| 5 | Node version in the docs workflow | `.github/workflows/docs-check.yml` | A second copy of the toolchain fact | CI drift |
| 6 | Frontend fallback table | `frontend/src/lib/phoenix/endpoints.ts` | A copy of `config/endpoints.json` that only tests use | Guarded duplicate |
| 7 | Env var documentation coverage | `phoenix.toml.example` vs code | A new env var can be undocumented | Process |
| 8 | `phoenix-config` compiled version fallbacks | `crates/kernel/phoenix-config/src/versions.rs` | Duplicate of `config/versions.json` by design (last resort) | Intentional, test-enforced |

## Already done in this pass

- SurrealDB client pin corrected from a stale `4.0.1` fallback to `4.1.0`.
- `SurrealConfig::validate()` and `SurrealEndpoint::validate_client()` added; every open validates.
- `SurrealEngine::connect_client` added; durable, Letta, subagents and swarm migrated to it.
- Swarm database names centralized in `identity`; Letta test namespace uses the canonical constant.
- Test-store port moved to `config/endpoints.json`.
- Literal inventory extended (hosts, ports, versions, machine paths, credential-shaped strings, direct connects) and wired into `hardcode-check`; 361 literals classified, 0 unallowlisted.
- Frontend endpoint-authority guard test added.

---

### Task 1: Make the ACP A2A card URL configurable

**Files:**
- Modify: `crates/plugins/protocols/phoenix-acp/src/core/mod.rs:362-440`
- Test: inline `#[cfg(test)]` in the same file

**Interfaces:**
- Produces: `AgentCardView::to_value_with_url(self, a2a_url: &str) -> Value`; the existing `to_value()` keeps a documented default for compatibility.
- The ACP server passes the configured A2A listener URL (from `config/endpoints.json` or its server settings).

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn the_a2a_card_uses_the_configured_url() {
    let value = AgentCardView::A2aCard.to_value_with_url("https://agents.example.com");
    assert_eq!(value["url"], "https://agents.example.com");
    assert_eq!(value["provider"]["url"], "https://agents.example.com");
}
```

- [ ] **Step 2: Run it and see it fail** (`cargo test -p phoenix-acp --lib a2a_card -j 1`).
- [ ] **Step 3: Implement `to_value_with_url`** and route the constant through it; keep `to_value()` delegating with the documented default.
- [ ] **Step 4: Pass the configured URL from the ACP server entry point** (search for `AgentCardView::` callers).
- [ ] **Step 5: Run** `cargo test -p phoenix-acp --lib -j 1`.
- [ ] **Step 6: Remove the ACP `localhost:7421` entry from `config/centralization-exceptions.json`.**
- [ ] **Step 7: Commit** `refactor(acp): take the A2A card URL from configuration`.

---

### Task 2: Move the attachment bucket default under PHOENIX_HOME

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-attachments/src/bucket_store.rs:1-40`
- Test: inline test in the same file

**Interfaces:**
- Produces: default directory `PHOENIX_HOME`-derived (or the OS temp dir when the home is unavailable), still overridable by `PHOENIX_BUCKET_DIR`.

- [ ] **Step 1: Write the failing test** that `durable_backend()` does not contain `C:/phoenix-bucket` and is absolute.
- [ ] **Step 2: Run and see it fail.**
- [ ] **Step 3: Resolve the default from the existing install/home context** (do not invent a new env name).
- [ ] **Step 4: Run the crate tests.**
- [ ] **Step 5: Remove the bucket entry from the exceptions file and commit**
  `fix(storage): default the attachment bucket under the Phoenix home`.

---

### Task 3: Portable toolchain pin

**Files:**
- Modify: `rust-toolchain.toml`
- Modify: `crates/kernel/phoenix-config/src/versions.rs` (`toolchain_pins_agree`)

- [ ] **Step 1: Update the test first**: assert the channel equals `versions.rust` exactly (no target suffix), and keep the MSRV floor assertion.
- [ ] **Step 2: Watch it fail** (`cargo test -p phoenix-config --lib toolchain_pins_agree -j 1`).
- [ ] **Step 3: Set `channel = "1.99.1"`** and document the Windows linker setup in the comment (the target is chosen by the host).
- [ ] **Step 4: Run the test.**
- [ ] **Step 5: Commit** `chore(toolchain): pin a host-independent Rust version`.

---

### Task 4: Refresh version examples in the CLI

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs:336-338,1138-1143`

- [ ] **Step 1: Replace `4.0.1` examples with the current pin** (read from `config/versions.json` conceptually; keep the unit test generic).
- [ ] **Step 2: Run** `cargo test -p phoenix-cli --lib version_matches -j 1`.
- [ ] **Step 3: Commit** `docs(cli): use the current SurrealDB version in examples`.

---

### Task 5: Single-source the Node version in the docs workflow

**Files:**
- Modify: `.github/workflows/docs-check.yml`

- [ ] **Step 1: Add a step that reads `config/versions.json`** (shell: node or PowerShell) and exposes the Node version as a step output.
- [ ] **Step 2: Use `node-version: ${{ steps.versions.outputs.node }}`** in `setup-node`.
- [ ] **Step 3: Run the workflow's commands locally** (`node scripts/docs/generate-facts.mjs --check`, `node scripts/docs/check-docs.mjs`) and commit
  `ci(docs): read the Node version from the toolchain authority`.

---

### Task 6: Guard env-var documentation coverage

**Files:**
- Create: `scripts/docs/check-env-vars.mjs`
- Test: `scripts/docs/check-env-vars.test.mjs`
- Modify: `.github/workflows/docs-check.yml`

**Interfaces:**
- Produces: a check that every `PHOENIX_*`/`SURREAL_*` environment variable read in `crates/**/*.rs` is mentioned in `phoenix.toml.example` or `docs/user/CONFIGURATION.md`, with a documented allowlist for test-only variables.

- [ ] **Step 1: Write the failing test** with a fixture containing an undocumented variable.
- [ ] **Step 2: Implement the scanner** (reuse the literal-extraction approach; resolve constants when the name is a `const`).
- [ ] **Step 3: Run it, document any missing variables, and add the step to the workflow.**
- [ ] **Step 4: Commit** `chore(docs): check that every environment variable is documented`.

---

### Task 7: Decide the frontend fallback

**Ruling (implemented): keep the hand-written fallback.** It is used only when
Vite's `define` is absent (tests), and `frontend/tests/unit/endpoint-authority.test.mjs`
asserts it equals `config/endpoints.json`, so drift already fails a test.
Generating it would add a build step for a value that is already guarded.
Cost if wrong: a test-only default could drift unnoticed if the guard test is
ever removed - the guard is the mitigation.

**Files:**
- Modify: `frontend/src/lib/phoenix/endpoints.ts` **or** keep it and document it
- Test: `frontend/tests/unit/endpoint-authority.test.mjs` (exists)

- [ ] **Step 1: Decide with evidence**: the fallback is only used when Vite's `define` is absent (tests). Either (a) generate it from `config/endpoints.json` at build time, or (b) keep it and rely on the guard test. Record the ruling in this plan.
- [ ] **Step 2: If (a), write the failing test** that the file is generated (`GENERATED` header), add the generator, and regenerate.
- [ ] **Step 3: Run** `cd frontend; node --test tests/unit/endpoint-authority.test.mjs`.
- [ ] **Step 4: Commit.**

---

### Task 8: Verification

- [ ] **Step 1: Run**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
node scripts/centralization/inventory-literals.mjs --check
node --test scripts/centralization/inventory-literals.test.mjs
node scripts/docs/check-docs.mjs
node scripts/docs/generate-facts.mjs --check
```

- [ ] **Step 2: Report** every command with its exit code, and any unverified configuration.

## Full-tree analysis (Phase 2) - additional soft-coding candidates

Measured on the current tree (2026-12-13), covering frontend, backend, storage and containers:

| Area | Evidence | Verdict |
|---|---|---|
| Database table names in queries | 58 table constants exist in `phoenix-storage-schema::schema`, but storage crates alone contain 887 raw-SQL table references (1,046 across all crates, 268 distinct names) | **Yes - Task 9** |
| Frontend/API contract | 1,714 distinct `"/..."` literals in frontend source; the 1,578-endpoint manifest is never referenced by the frontend | **Yes - Task 10** |
| Timeout literals | `from_secs(5)` x101, `from_secs(2)` x72, `from_secs(30)` x70, `from_secs(10)` x47, `from_secs(1)` x46, `from_secs(60)` x41, `from_millis(100)` x35, ... | **Triage - Task 11** |
| Header/cookie names | `x-request-id` in two frontend files and the Rust middleware; `config/protocol.json` is the declared wire contract | **Yes (small) - Task 12** |
| Containers | `Dockerfile.production` uses `ARG PHOENIX_PORT` + `EXPOSE ${PHOENIX_PORT}`; compose relies on host networking | No - already dynamic |
| Browser storage keys | No literal `localStorage`/`sessionStorage` keys found | No |
| Direct DB connects | 0 outside the engine | Done |
| Hosts, ports, versions, machine paths, credentials | 361 literals classified, 0 unallowlisted | Done (ratchet) |

### Task 9: Use schema table constants in queries

**Files:** `crates/platform/storage/phoenix-storage-schema/src/schema/mod.rs` (constants), `crates/platform/storage/**/src/**/*.rs`, `scripts/centralization/inventory-literals.mjs`

- [ ] **Step 1: Add a ratchet test** that finds string literals matching an existing `pub const X_TABLE` value inside storage crates and fails above a checked-in baseline.
- [ ] **Step 2: Record the baseline** (currently hundreds) so it can only shrink.
- [ ] **Step 3: Migrate one repository at a time** to `schema::<TABLE>` constants, running that crate's tests each time.
- [ ] **Step 4: Lower the baseline** as files are migrated.
- [ ] **Step 5: Commit** per repository family.

### Task 10: Contract-check the frontend against the API manifest

**Files:** `frontend/src/lib/**`, `qa/endpoint-manifest.json`, new `frontend/tests/unit/api-contract.test.mjs`

- [ ] **Step 1: Write the failing test** that extracts API paths from the frontend transport modules and asserts each appears in `qa/endpoint-manifest.json` (normalizing `{param}` segments).
- [ ] **Step 2: Run it and record the mismatches** in a reviewed baseline.
- [ ] **Step 3: Fix or remove dead client paths**, and regenerate the manifest if it is stale (`scripts/api/...` generator).
- [ ] **Step 4: Commit** `test(frontend): keep API paths in the shared manifest`.

### Task 11: Triage timeout literals

**Files:** `config/defaults/*.toml`, owning crates

- [ ] **Step 1: Classify the top literals**: operator-tunable (move to typed config/defaults), internal safety bound (keep as a named constant in one module), or test-only.
- [ ] **Step 2: For each operator-tunable value, add the config field with the existing default** and a test proving the default did not change.
- [ ] **Step 3: Do not mass-rewrite**; one subsystem per commit.
- [ ] **Step 4: Commit.**

### Task 12: Share header and cookie names through the protocol contract

**Files:** `config/protocol.json`, generated `frontend/src/lib/generated/protocol.ts`, `phoenix-api-kernel/src/auth.rs`, `frontend/src/lib/phoenix/{client,config}.ts`

- [ ] **Step 1: Inspect `config/protocol.json`** for an existing header/cookie section.
- [ ] **Step 2: Add the request-id header name and session cookie name** (generate `protocol.ts`).
- [ ] **Step 3: Replace the literals** on both sides with the generated constants.
- [ ] **Step 4: Commit.**

## Safe execution order

Tier A - no runtime behavior can change (do first):
1. Task 10 test only: frontend API paths checked against `qa/endpoint-manifest.json`.
2. Task 4: generic version examples in `phoenix-cli` (comments and test literals).
3. Task 6: env-var documentation ratchet (implemented; baseline recorded).
4. Task 5: Node version read from `config/versions.json` in the docs workflow (implemented).
5. Task 7: frontend fallback ruling (recorded, no code change).
6. Repository hygiene: untrack unreferenced artifacts (done).
7. Documentation truth corrections (done).

Tier B - behavior-preserving, but each needs its test:
8. Task 9 on ONE storage repository, with a shrinking baseline.
9. Task 12: header/cookie names from the protocol contract (byte-identical values).
10. Task 1: injectable ACP card URL (default output unchanged).
11. Task 3: host-independent toolchain pin (verify with a build).
12. Task 11: move one operator-tunable timeout to config with a default-preservation test.

Tier C - needs a design decision before any edit:
13. Task 2: bucket directory move (existing data location).
14. Workspace-wide lint opt-in.
15. Wiring the orphan test files.
16. Removing entries from the centralization allowlist.

## Acceptance criteria

- `config/versions.json` is the only version definition; every consumer is generated or checked.
- `config/endpoints.json` is the only topology definition.
- `phoenix-surreal-engine` is the only crate that opens SurrealDB client connections.
- No unallowlisted URL/host/port/version/machine-path/credential literal exists in source.
- Every allowlist entry has a reason; `KNOWN DEBT` entries have an owning follow-up task here.
- Frontend production code derives the API base from the page origin.

## Self-review

- Coverage: frontend (Tasks 5–7), backend (Tasks 3, 6), database (Tasks 1–2), plus the already-done connection owner.
- The intentional exceptions (OAuth callbacks, bootstrap installers, OS probes, template examples) are preserved, not deleted.
- No task changes behavior except the two documented default paths (bucket directory, card URL), each with a test.
