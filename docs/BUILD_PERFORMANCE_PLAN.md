# Phoenix Build Performance & Crate Splitting Plan

> **Status:** Phase 0 partially implemented — `scripts/build-fast.ps1` added (adaptive jobs, optional sccache, opt-in so existing `-j 1` scripts are untouched). Measured machine: 16 logical cores but only 5.9 GB RAM → helper computes `-j 2`, confirming why the repo defaulted to serial builds. The dev profile is already tuned (`line-tables-only`, `incremental`, `codegen-units = 256`, dependency debug off). Phases 1–6 pending approval.
> **Prepared:** 2026-11-23
> **Measured from:** workspace source analysis + `cargo build -p phoenix-cli --bin phoenix -j 1` logs

---

## 1. Current state (measured)

### 1.1 Largest crates

| Crate | Lines | Files | In CLI build | Feature gates |
|---|---:|---:|---|---|
| `phoenix-api` | 111,937 | 142 | Yes | None |
| `phoenix-brain-agent` (experimental) | 107,241 | 421 | **No — excluded** | Yes |
| `phoenix-agent-terminal-ui` | 106,107 | 258 | No (desktop only) | None |
| `phoenix-storage-surrealdb` | 80,054 | 242 | Yes | Yes |
| `phoenix-memory` | 35,271 | 93 | Yes — current bottleneck | None |
| `phoenix-agent-ai` | 35,168 | 85 | Yes | None |
| `phoenix-superagent` | 33,727 | 94 | Yes | None |
| `phoenix-api-parity` | 32,154 | 33 | Mirror | None |
| `phoenix-cli` | 27,362 | 73 | Target | — |

Workspace total: **~1.02 M lines / 135 crates**. Top four shipping crates ≈ 262 k lines.

### 1.2 Observed build behavior

- Command used: `cargo build -p phoenix-cli --bin phoenix -j 1`
- Single job (`-j 1`) forces serial rustc invocation.
- Log stalls for minutes on individual large crates (`phoenix-memory`, `phoenix-storage-surrealdb`) because rustc only prints on crate completion.
- Full clean check measured ~13 minutes; cold rebuilds are longer.
- ~213 k lines (the two largest crates) are already excluded from shipping builds — do not regress this.

### 1.3 Root causes

1. Monolithic crates with no feature gates compile unused subsystems.
2. `-j 1` ignores available CPU parallelism.
3. Heavy generic/macro monomorphization (`axum`, `serde`, repository traits).
4. Large debug binary (~140 MB) makes linking expensive.

---

## 2. Objectives

1. Cut clean CLI build time by **≥ 50%** and incremental rebuilds by **≥ 80%**.
2. Reduce the number of crates compiled for a CLI-only target.
3. Keep every existing feature, module, and endpoint functional — this plan is **non-destructive** (same rule as the consolidation plan).
4. Preserve the exclusion of experimental/desktop crates from shipping builds.

---

## 3. Phase 0 — Build configuration (instant, no code change)

### Steps
1. Change the canonical build command from `-j 1` to `-j <cores>`:
   - `start.ps1`, `dev-backend.ps1`, `scripts/*`, `docs/*` references.
   - Determine cores at runtime: PowerShell `$env:NUMBER_OF_PROCESSORS`, or `-j 4` conservative default.
2. Add `sccache` support:
   - Detect `sccache` on PATH; set `RUSTC_WRAPPER=sccache` in build scripts and CI when available.
   - Never require it — fall back silently.
3. Tune dev profile in root `Cargo.toml`:
   ```toml
   [profile.dev]
   debug = 1              # was full — halves debug info volume
   split-debuginfo = "packed"

   [profile.dev.package."*"]
   debug = 0              # dependencies need no debug info
   ```
4. Document the persistent `CARGO_TARGET_DIR` convention (`C:\phx-t` dev, `C:\phx-verify` isolation).

### Gate
- Clean build time measured before/after; no new compile errors.
- `-j 1` still works for constrained environments (documented fallback).

### Risk / rollback
- Low. Each change is a config edit; revert one commit.

---

## 4. Phase 1 — Feature-gate the proactive/AI subsystems

Target: `phoenix-superagent` (33.7 k lines), `phoenix-agent-ai` (35.2 k lines).

### Steps
1. Add features to `phoenix-agent-ai`:
   ```toml
   [features]
   default = ["oauth", "providers-extra"]
   oauth = []
   providers-extra = []
   voice = []
   ```
   Gate OAuth modules, extra providers, and voice code with `#[cfg(feature = ...)]`.
2. Add features to `phoenix-superagent`:
   ```toml
   [features]
   default = []
   proactive = []
   ```
   Make the crates that pull it in use `default-features = false` unless proactive behavior is requested.
3. In `phoenix-cli`/host composition, make the dependency optional:
   ```toml
   phoenix-superagent = { workspace = true, optional = true }
   [features]
   proactive = ["phoenix-superagent"]
   ```
4. Preserve a `full` feature that enables everything (so no capability is lost).

### Gate
- `cargo check -p phoenix-cli --bin phoenix` (no proactive) passes.
- `cargo check -p phoenix-cli --bin phoenix --features full` passes.
- `cargo test -p phoenix-agent-ai --all-features --lib` passes.

### Risk / rollback
- Medium — gating must not hide types used across crates. Mitigate by compiling with `--all-features` in CI.

---

## 5. Phase 2 — Feature-gate memory subsystems

Target: `phoenix-memory` (35.3 k lines) — the crate the current build stalls on.

### Steps
1. Inventory modules in `phoenix-memory/src` and group them:
   - `core` (always), `graph` (graph-engine integration), `vector` (embeddings), `consolidation`, `retrieval`.
2. Add:
   ```toml
   [features]
   default = ["core", "retrieval"]
   core = []
   retrieval = []
   graph = []
   vector = []
   consolidation = []
   full = ["core", "retrieval", "graph", "vector", "consolidation"]
   ```
3. Wrap module declarations with `#[cfg(feature = "...")]`.
4. Update dependents (CLI, API, agent) to request only needed features; keep `full` available.

### Gate
- CLI check without optional features passes.
- Memory-related tests with `full` pass.
- A runtime smoke test confirms recall/consolidation behavior when enabled.

### Risk / rollback
- Medium-high — memory behavior is central. Mitigate by defaulting to the currently-used feature set so **default builds behave identically**.

---

## 6. Phase 3 — Feature-gate API route families

Target: `phoenix-api` (111.9 k lines) — largest shipping crate.

### Steps
1. Inventory `phoenix-api/src/routes/*` top-level modules.
2. Group into feature families:
   - `routes-core` (always), `routes-company`, `routes-evolution`, `routes-parity`, `routes-web`, `routes-integrations`.
3. Add features mirroring Phase 1/2 pattern; gate `pub mod` declarations.
4. Wire the router composition with `#[cfg(feature = ...)]` so disabled families are not registered.
5. Keep a `full` feature enabling all families; CI builds `full`.

### Gate
- CLI-only build (minimal features) passes.
- `cargo check -p phoenix-api --all-features` passes.
- All API families still respond when built with `full` (154-endpoint probe).

### Risk / rollback
- Medium — route registration is easy to misconfigure. Mitigate with a startup test that asserts expected route count per feature set.

---

## 7. Phase 4 — Split `phoenix-storage-surrealdb` repositories

Target: 80 k lines, 242 files. It already has features; this phase is structural.

### Steps
1. Identify repository modules: `identity`, `memory`, `task`, `unification`, `audit`, `usage`, `attachment`.
2. Define dependency rule: a new `phoenix-repos-*` crate may depend only on `phoenix-core` + storage primitives, never on `phoenix-config` or `phoenix-api`.
3. Extract one repository family per release (start with `audit` and `usage` — smallest, least coupled).
4. Leave re-export shims in `phoenix-storage-surrealdb` so existing imports keep compiling (non-destructive rule).
5. Repeat per family until the crate is a thin composition layer.

### Gate
- `cargo check --workspace` after each extraction.
- Storage tests pass unchanged through the shims.

### Risk / rollback
- High if done all at once. Mitigate with one family per commit.

---

## 8. Phase 5 — Split `phoenix-api` into composition crates (long-term)

Only after Phase 3 proves feature gating works.

### Target structure
```
phoenix-api-core        (router composition, shared middleware)
phoenix-api-company     (company workspace routes)
phoenix-api-evolution   (evolution/self-improvement routes)
phoenix-api-parity      (existing mirror crate stays)
phoenix-api             (thin aggregator, re-exports everything)
```

### Non-destructive rule
`phoenix-api` keeps re-exporting every type/route; no consumer changes required.

### Gate
- All existing imports compile unchanged.
- 154-endpoint probe green.

---

## 9. Phase 6 — CI enforcement

1. Add a CI job that builds the CLI with **minimal features** and **all features**.
2. Add a build-time report: `cargo build --timings` stored as an artifact per release, so regressions are visible.
3. Add a guard that fails if `phoenix-brain-agent` or `phoenix-agent-terminal-ui` enter the default workspace members.

---

## 10. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Feature gating hides a type used cross-crate | High | `--all-features` CI build; `full` feature preserved |
| Default feature set changes behavior | High | Defaults set to current behavior; runtime smoke tests |
| Route gating breaks endpoint registration | High | Startup route-count assertion per feature set |
| Splitting breaks imports | Medium | Re-export shims in every split |
| `-j 4` causes OOM on constrained machines | Medium | Document `-j 1` fallback; CI keeps 1–2 jobs |
| sccache cache poisoning | Low | Optional, keyed by toolchain + target |

---

## 11. Success criteria

1. Clean CLI build ≥ 50% faster than the measured ~13-minute baseline.
2. Incremental rebuild ≥ 80% faster via sccache + feature gating.
3. `cargo check -p phoenix-cli --bin phoenix` compiles fewer crates than today.
4. `--features full` and `--all-features` builds pass.
5. No feature, module, endpoint, or type removed.
6. Experimental/desktop crates remain excluded from shipping builds.

---

## 12. Effort estimate

| Phase | Estimate | Risk |
|---|---|---|
| 0 — Build config | 1–2 h | Low |
| 1 — AI/proactive features | 3–5 h | Medium |
| 2 — Memory features | 3–5 h | Medium-High |
| 3 — API route features | 5–8 h | Medium |
| 4 — Storage repo split | 8–12 h | High |
| 5 — API crate split | 12–20 h | High |
| 6 — CI enforcement | 2–3 h | Low |
| **Total** | **34–55 h** | — |
| **Phases 0–2 only** | **7–12 h** | — |

---

## 13. Decisions needed

1. Approve phases in order (or choose only 0–2).
2. Confirm available CPU cores / memory for `-j` default (4? 8?).
3. Confirm whether `sccache` is installed or should be added to tooling docs.
4. Confirm that a `full` feature enabling all capabilities must remain available.
