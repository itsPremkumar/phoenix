# Phoenix-API Full Crate Split Plan — Advanced, Complete

> **Status:** Proposed
> **Prepared:** 2026-11-23
> **Goal:** split `phoenix-api` (74,081 lines) into the maximum practical number of small crates for compile speed, preserving every path and feature.

---

## 1. Measured state

| Region | Lines | Files | Internal refs | Status |
|---|---:|---:|---:|---|
| `routes/cognitive` | 7,855 | 11 | 0 | ✅ already `phoenix-api-cognitive` |
| `routes/collaboration` | 10,223 | 15 | 17 | ✅ already `phoenix-api-collaboration` |
| `routes/core` | 5,055 | 9 | 0 | ✅ already `phoenix-api-core` |
| `routes/evolution` | 2,824 | 8 | 0 | ✅ already `phoenix-api-evolution` |
| `routes/execution` | 8,245 | 16 | 3 | ✅ already `phoenix-api-execution` |
| `routes/governance` | 1,919 | 12 | 0 | ✅ already `phoenix-api-governance` |
| `routes/company` | 17,224 | 10 | 441 | ❌ to split |
| `routes/integrations` | 11,110 | 17 | 208 | ❌ to split |
| `routes/parity` | 32,098 | 32 | 608 | ❌ to split |
| `src/lib.rs` | 9,166 | 1 | — | ❌ monolith |
| `src/workforce.rs` | 3,598 | 1 | — | ❌ monolith |

6 of 9 route families are already extracted. The remaining 3 + `lib.rs` are 100% of the work.

---

## 2. Why the remaining 3 resisted extraction

All reference helpers still in phoenix-api root:
- `crate::{AppState, Principal, api_error, phoenix_error}`, `crate::workforce::{swarm_or_404, alpha_swarm_metrics, ...}`
- `crate::routes::{iso_now, require_ledger, api_error_json, require_workflows_read}`
- `crate::routes::parity::{ledger_for, map_error, new_id, not_found, ...}`
- `crate::routes::browser::require_permission`, `collaboration::live::publish_room_event`
- `crate::routes::command_handlers::{execute, alpha_system_catalog, ...}`
- `crate::routes::operations::store_credential_secret`, `projects::{resolve, project_memory_scope}`, `policy::admission_verdict`

Earlier parity-only attempt → 800+ errors. Solution: move shared helpers into foundation crates FIRST.

---

## 3. Target crate graph (full subdivision — ~10 new crates)

```
phoenix-api-kernel (existing — extend in Phase 0)
   │  AppState, auth, Extras, api_error, iso_now, kv_*, require_ledger, parity_helpers
   │
   ├── phoenix-api-shared-helpers (NEW #1, ~5,000 lines)
   │      workforce.rs + command_handlers/operations/policy/projects helpers
   │      │
   │      ├── phoenix-api-company-core (NEW #2, ~4,700 lines)  [companies, company, company_blueprints]
   │      ├── phoenix-api-company-workforce (NEW #3, ~4,500)   [workforce, workforce_restart_recovery]
   │      ├── phoenix-api-company-apex (NEW #4, ~5,581)        [apex.rs — after parity helpers available]
   │      │
   │      ├── phoenix-api-parity-peer (NEW #5, ~6,900)         [peer_* cluster incl. 4 zero-ref files]
   │      ├── phoenix-api-parity-completion (NEW #6, ~6,500)    [completion, completion_engine]
   │      ├── phoenix-api-parity-surfaces (NEW #7, ~5,900)     [surfaces, office, company_ops]
   │      ├── phoenix-api-parity-ext (NEW #8, ~4,000)          [20 small *_ext.rs files]
   │      └── phoenix-api-parity-misc (NEW #9, ~6,000)         [tail, ops_tail, scheduled, free_router, harness, intelligence]
   │
   ├── phoenix-api-integrations (NEW #10, 11,110 lines)         [kept whole — internal refs 208, cohesive]
   │
   └── phoenix-api (thin: ~10,000 lines — router composition + re-exports of all families)
```

**Total: 10 new crates.** `phoenix-api` shrinks from 74,081 → ~10,000 lines.

---

## 4. Phase 0 — extend `phoenix-api-kernel` (no new crate)

Move remaining small helpers into the existing kernel:
- `require_workflows_read` (routes/mod.rs)
- `approval_json` (lib.rs:2649)
- `resolve_owner` if needed
- keep `pub use` shims in phoenix-api

**Gate:** `cargo check -p phoenix-api` → 0 errors.

---

## 5. Phase 1 — `phoenix-api-shared-helpers` (NEW #1)

Copy into one crate that all 3 families can depend on (no cycles):
- `workforce.rs` (3,598), `workforce_restart_recovery` helpers
- `command_handlers` shared fns: `execute`, `alpha_system_catalog`, `canonical_name`, `has_handler`, `remapped_arguments`
- `operations::store_credential_secret`
- `policy::admission_verdict`
- `projects::{resolve, project_memory_scope}`
- `browser::require_permission` wrapper if not in kernel

Parent re-exports under historical paths (`crate::workforce::*`, etc.).

**Gate:** `cargo check -p phoenix-api-shared-helpers` + `cargo check -p phoenix-api` → 0 errors.

---

## 6. Phase 2 — company subdivisions (NEW #2, #3, #4)

Per measured boundaries:
- **#2 company-core:** `git mv` companies.rs, company.rs, company_blueprints.rs (~4,700 lines, 0–1 internal refs) — cleanest first
- **#3 company-workforce:** workforce.rs + workforce_restart_recovery.rs (~4,500 lines) — uses shared-helpers
- **#4 company-apex:** apex.rs (5,581 lines, 287 refs) — LAST, after parity helpers are in shared-helpers

Parent `routes/company/mod.rs` becomes `pub use` for each sub-crate module.

**Gate per sub-crate:** `cargo check -p <crate>` then full CLI check after batch.

---

## 7. Phase 3 — parity subdivisions (NEW #5–#9)

Per measured file sizes/refs:
- **#5 parity-peer:** peer_network, peer_discovery, peer_delivery, peer_invite, peer_github, peer_pairing_throttle (~6,900 lines; 4 files have 0 refs)
- **#6 parity-completion:** completion + completion_engine (~6,500; completion_engine has 1 ref)
- **#7 parity-surfaces:** surfaces, office, company_ops (~5,900)
- **#8 parity-ext:** channels_ext, agents_ext, goals_ext, missions_ext, mods_ext, workflows_ext, evolution_ext, autonomy, intelligence, arena_ext, integrations, mcp_ext, apex_tail, gateway_aliases (~4,000)
- **#9 parity-misc:** tail, ops_tail, scheduled, free_router, harness (~6,000)

Each gets kernel + shared-helpers deps; parent re-exports.

**Gate per sub-crate:** `cargo check -p <crate>` then full CLI check after batch.

---

## 8. Phase 4 — integrations (NEW #10)

`git mv` the whole `routes/integrations` (11,110 lines, 208 refs) into one crate.
It's cohesive (command handlers, browser, MCP, etc.) — splitting further would fragment tightly-related code. Deps: kernel + shared-helpers + command_handlers helpers.

**Gate:** `cargo check -p phoenix-api-integrations` + full CLI check.

---

## 9. Phase 5 — `lib.rs` monolith (optional, 0 new crates)

After all above:
- Group ~60 direct handlers by domain into files inside phoenix-api (models, tools/jobs, memory, runs, sessions/usage).
- No compile benefit by itself (same crate). Skip unless readability is the goal.

---

## 10. Execution order summary

```
Phase 0: extend kernel (no crate)
Phase 1: shared-helpers                [NEW #1]
Phase 2: company-core, -workforce, -apex   [NEW #2,#3,#4]
Phase 3: parity-peer, -completion, -surfaces, -ext, -misc  [NEW #5–#9]
Phase 4: integrations                  [NEW #10]
Phase 5: lib.rs regroup (optional, 0 crates)
```

Each phase = 1+ commits. Verify with `cargo check -p <crate>` (fast) and batch full CLI checks.

---

## 11. Verification gates

- `cargo check -p <new crate>` → 0 errors
- `cargo check -p phoenix-cli --bin phoenix` → exit 0 after each batch
- `cargo test -p phoenix-api --lib` → no new failures (pre-existing TaskRow errors known)
- 154-endpoint probe → 0 × 404 (re-exports keep routes registered)
- `git status` shows `R` (renames), not `D`+`A`

---

## 12. Non-destructive guarantees

- `git mv` preserves history.
- Parent keeps `pub use` for every moved module → all `phoenix_api::routes::<family>::<module>` paths work.
- No endpoint, handler, or feature removed.
- Each phase is revertible via `git revert`.

---

## 13. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| helper crate cascades | High | Move whole workforce.rs + helpers together, re-export from parent |
| apex (287 refs) still coupled | Medium | Extract last after parity helpers are in shared-helpers |
| parity-ext cross-refs between `_ext` files | Medium | Keep all ext files in ONE crate (#8) |
| private items in kernel | Low | Make pub (kernel is the shared crate by design) |
| too many crates → Cargo.toml churn | Medium | Generated script for wiring; one commit per phase |

---

## 14. Decision needed

Execute Phase 0 + 1 first (foundation), then Phases 2–4 (the 9 family crates)? That's the full 10-crate split.
