# Phoenix Storage-SurrealDB — Complete Crate Split Plan

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **Status:** In progress — Phase 2 partially done (new crates exist but uncommitted)
> **Prepared:** 2026-11-23 (revised with measured data)
> **Goal:** split the 71,473-line `phoenix-storage-surrealdb` into small crates for incremental compile speed.

---

## 1. Current state (measured 2026-11-23)

### Crates already extracted (exist on disk, some uncommitted)
| Crate | Source | Lines |
|---|---|---:|
| `phoenix-storage-records` | records/ | 3,395 |
| `phoenix-storage-schema` | schema/ | 4,312 |
| `phoenix-storage-artifacts` | artifact/, checkpoint/ | 786 |
| `phoenix-storage-attachments` | attachment_store/, bucket_store | 557 |
| `phoenix-storage-backup` | backup/ | ~500 |
| `phoenix-storage-live` | live_hub, changefeed | 477 |
| `phoenix-surreal-engine` | connection/, config, error | ~1,230 |

### What's left in `phoenix-storage-surrealdb/src` (71,473 → remaining)
| Folder/file | Lines | Files | `crate::` refs |
|---|---:|---:|---:|
| `repositories/` | 39,729 | 66 | 710 |
| `compat/` | 14,468 | 16 | 1,222 |
| `contracts/` | 6,209 | 62 | ~96 |
| `continuity/` | 1,052 | 14 | ~30 |
| `persistence/` | 564 | 9 | ~20 |
| `support/` | 758 | 5 | 5 |
| `memory_substrate.rs` | 3,099 | 1 | — |
| `company_project_recall.rs` | 949 | 1 | — |
| `runtime.rs` | 801 | 1 | — |
| misc root files | ~1,000 | 4 | — |

**53 crates depend on `phoenix-storage-surrealdb`** — every split must preserve the exact re-export surface.

---

## 2. Corrected facts (earlier plan had inflated numbers)

| Earlier claim | Actual |
|---|---:|
| `query_with` 978 sites | **605** |
| `value<T>`/`optional<T>` 3,528 calls | **135** |
| `transaction<F,T>` 95 sites | **~1** closure-style |
| `query::<T>` 978 | **3** explicit turbofish |

→ Type-erasure is still the right architecture but the effort is ~740 sites, not 4,500.

---

## 3. Architecture target (final crate graph)

```
phoenix-surreal-engine (exists — the ONLY crate using surrealdb::)
        │
        ├── phoenix-storage-contracts (traits + error types) — foundation
        │       │
        │       ├── domain crates (see Phase 2) — each depends on contracts + records + engine
        │       │
        │       └── phoenix-storage-facade (compat/store + runtime) — composition root
        │
        └── phoenix-storage-surrealdb (thin shim, ~130 lines — re-exports everything)
```

**Rules:**
1. Only `phoenix-surreal-engine` may `use surrealdb::`
2. Domain crates never depend on each other — inject `Arc<dyn Trait>`
3. The facade owns all ~100 `Arc<dyn Trait>` fields and `forward_scoped_to!` macro
4. Shim preserves every `pub use` path for the 53 consumers

---

## 4. Phase 1 — Finish the foundation (do first)

### 1a. `phoenix-storage-contracts` (NEW)
- Move `contracts/` (6,209 lines, 62 files) — trait definitions + error types
- Also move `error.rs`, `records` re-exports stay
- Parent re-exports: `pub use phoenix_storage_contracts::*;`
- **Gate:** `cargo check -p phoenix-storage-contracts` + full check

### 1b. Type-erasure boundary (in `phoenix-surreal-engine`)
Replace generic methods with a JSON-based API (already partly done by the existing engine crate):
```rust
pub enum Param { Str, Int, Bool, Json, RecordId, Null }
pub struct TxContext<'a> { ... }
impl SurrealEngine {
    pub async fn query_json(&self, sql, &[Param]) -> Result<Vec<Value>>;
    pub async fn execute(&self, sql, &[Param]) -> Result<()>;
}
```
Rewrite the **605** `query_with` + **135** `value/optional` sites across consumers.
**Hard part:** SurrealDB `Value` → JSON loses `Datetime`, `Decimal`, `Geometry`, `RecordId`. Need ONE conversion table with round-trip tests BEFORE migrating queries.
**Gate:** measure rlib size drop before continuing.

---

## 5. Phase 2 — Domain crates from `repositories/` (39,729 lines)

Split by domain into ≤5,000-line crates (each depends on contracts + records + engine):

| New crate | Source files | ~Lines |
|---|---|---:|
| `phoenix-storage-core-repos` | core.rs, references.rs, common.rs | 5,120 |
| `phoenix-storage-memory-repos` | memory*, recall, working_memory, session_search, context_windows, graph_repository | ~11k → split into `memory-records` / `memory-recall` / `memory-graph` if needed |
| `phoenix-storage-swarm-repos` | swarm, bot, delegation, peer, managed_subagent | 4,200 |
| `phoenix-storage-work-repos` | task, scheduled, job, workflow, automation, board, project | 4,400 |
| `phoenix-storage-governance-repos` | approval, audit, capability_ledger, identity, estop, scope, ownership | 2,600 |
| `phoenix-storage-evolution-repos` | proactive (3,654), evolution, learning, assessment, scorecard, overnight, plan_evolution | 5,400 |
| `phoenix-storage-company-repos` | company_os, company_project_recall, war_room, mcp_task | 2,800 |

Also move standalone root files into their natural crates:
- `memory_substrate.rs` (3,099) → memory domain
- `company_project_recall.rs` (949) → company domain
- `recall.rs`, `working_memory.rs` → memory domain

**Gate per crate:** `cargo check -p <crate>`, then full check after each wave of 2–3.

---

## 6. Phase 3 — Facade + shim

- `phoenix-storage-facade`: `compat/store/` (14,468) + `runtime.rs` (801) — the composition root with all `Arc<dyn Trait>` fields
- `phoenix-storage-surrealdb` shrinks to ~130 lines of `pub use` re-exports
- Port `forward_scoped_to!` macro; golden test `scoped_to()`
- Feature flags: `default = ["core","memory","swarm","work","governance","evolution","company"]`, `embedded-db = ["phoenix-surreal-engine/embedded-db"]`

**Gate:** all 53 consumers compile unchanged (`cargo check --workspace`).

---

## 7. Phase 4 — Unlock parallel builds

```bash
cargo build --release -p phoenix-cli -j 3   # was forced -j 1 at 2.1 GB peaks
```
Profile overrides for engine + facade (`opt-level=0`, `codegen-units`).

---

## 8. Verification gates (every phase)

- `cargo check -p <new crate>` → 0 errors
- `cargo check -p phoenix-cli --bin phoenix` → exit 0 after each batch
- `cargo check --workspace` → all 53 consumers green
- Type round-trip tests for Datetime/Decimal/RecordId/Geometry
- `cargo tree -i phoenix-surreal-engine` → single path from every domain crate
- `git status` shows `R` (renames)

---

## 9. Non-destructive guarantees

- `git mv` preserves history
- Parent re-exports keep all paths (`phoenix_storage_surrealdb::X`)
- No endpoint, trait, or feature removed
- Each phase revertible

---

## 10. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| JSON type fidelity loss | High | conversion table + round-trip tests before query migration |
| 53 consumers break | High | shim preserves exact re-export surface; check each phase |
| `scoped_to()` drift | Medium | port macro + golden test |
| Split makes cold build worse | Medium | measure rlib drop after Phase 1; abort if not |

---

## 11. Honest assessment

The new storage crates (attachments/backup/live/engine) that already exist are Phase-2-style pure moves — good. But the two hard parts remain:
1. **contracts extraction** (6,209 lines, 62 files) — mechanical but large
2. **type-erasure** (~740 sites) — the real architectural change, with data-fidelity risk

This is a multi-day refactor. The compile-speed payoff is real for incremental builds (change one repository → recompile ~4k lines instead of 71k), but requires discipline: after Phase 1, keep domain crates small and never add `surrealdb::` imports outside the engine.

---

## 12. Decision needed

Execute Phase 1a (extract `phoenix-storage-contracts`) first? That's the mechanical foundation. Phase 1b (type-erasure) should follow only if measurements justify it.
