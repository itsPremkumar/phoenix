# `compat/store.rs` — full explanation

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**File:** `crates/platform/storage/phoenix-storage-surrealdb/src/compat/store.rs`
**Size:** 14,384 lines / 459 KB — the single largest Rust file in the workspace.

---

## 1. What it is

It is a **compatibility facade** ("compat") around the typed SurrealDB repositories.
One `Store` struct implements **56 repository traits** by delegating to an inner
`Repositories` bundle of `Arc<dyn Trait>` objects. Every other part of Phoenix talks
to this one `Store`, so the storage engine can change without touching callers.

---

## 2. Structure (from top to bottom)

### 2.1 Helper functions (lines 1–20)
```rust
fn unavailable<T, E: From<PhoenixError>>(operation: &str) -> Result<T, E> { ... }
fn parse_key<T: FromStr>(raw: &str) -> Result<T> { ... }
```
`unavailable()` returns `PhoenixError::Unavailable("SurrealDB facade operation {op}
is not yet exposed by a typed repository")`. It is used by 167 methods that are
declared but **not implemented** — the trait surface is larger than the current
storage implementation.

### 2.2 `Repositories` struct (lines 23–86)
~60 fields, each `Arc<dyn SomeRepository>`:
```rust
pub struct Repositories {
    pub autopilot: Arc<dyn AutopilotRepository>,
    pub batches:   Arc<dyn BatchRepository>,
    pub memory:    Arc<dyn MemoryRepository>,
    pub unification: Arc<SurrealUnificationRepository>,  // the only concrete type
    ... // 60 total
}
```
This is the "portfolio" of all typed repositories. Each one is a trait object,
so calls go through a vtable (no inlining).

`impl Repositories { fn scoped_to(&self, owner_id) -> Self }` (lines 87–161)
returns a copy where each repository is re-bound to a given owner (multi-tenancy).

### 2.3 `Store` struct (line 157)
```rust
#[derive(Clone)]
pub struct Store {
    repositories: Arc<Repositories>,
    owner_id: String,
}
```
Only two fields! Everything else is methods.

### 2.4 `impl Store` — the inherent facade (lines 162–7660, ~7,500 lines)
~1,000 async convenience methods (`record_affective`, `list_scenarios`, …).
Two kinds:
- **Real delegators** — ~500 call `self.repositories.<repo>.<method>(...).await`.
- **Stubs** — 167 call `unavailable("<name>")` with `#[allow(unused_variables)]`
  because the arguments are unused.

### 2.5 56 trait impls for `Store` (lines 7661–14384)
```
impl crate::AgentMessageRepository for Store
impl crate::ApprovalRepository for Store
impl crate::ArtifactRepository for Store
... 56 in total, ending with WorktreeRepository at line 14373
```
Each implements a trait by forwarding to the matching field in `Repositories`.
Example:
```rust
async fn send_agent_message(&self, ...) -> Result<AgentMessageRow> {
    self.repositories.agent_messages
        .send_agent_message(...).await
}
```

---

## 3. By the numbers

| Metric | Value | Meaning |
|---|---|---|
| 1,523 `async fn` | generated Future state machines, one per method |
| 1,364 `.await` | async delegation sites |
| 56 trait impls | the repository interfaces `Store` satisfies |
| ~60 `Arc<dyn>` fields | vtable dispatch, no inlining |
| 497 `self.repositories.` | real delegations |
| 167 `unavailable()` | declared-but-unimplemented methods |
| 201.6 MB rlib | second-largest artifact in the graph |
| 1,851–2,153 MB peak rustc RAM | the OOM hotspot we fought all session |

---

## 4. Why it is the #1 compile-time problem

1. **1,523 async functions** → rustc generates 1,523 anonymous Future types, each
   with a layout, drop glue and `impl Future`. This is per-crate work that cannot
   be cached per function.
2. **All in one crate** → touching `store.rs` or any of its ~60 dependencies forces
   the whole 201 MB rlib to be recompiled and everything downstream (81 crates)
   with it.
3. **Monomorphization** of the SurrealDB generic query surface happens here — we
   proved it is independent of `opt-level` (0 and 3 used identical RAM at equal CPU).
4. **Trait-object dispatch** → `Arc<dyn Trait>` means every call is indirect; the
   compiler can't optimize across those boundaries, so it still emits full generic
   machinery for each method signature.

---

## 5. Is it badly written? No — but it is a design trade-off

It is mechanical, repetitive glue. That is intentional:
- **Pros:** single stable `Store` API for all callers; new storage backends can be
  swapped behind the traits; owner scoping is centralized; 167 stubs let the trait
  surface grow ahead of the implementation.
- **Cons:** enormous compile cost; stubs still cost full codegen even though they
  never do work.

It is essentially what a code generator would emit — and that is the clue to the fix.

---

## 6. Can it be removed or optimized?

| Option | Feasibility |
|---|---|
| Delete it | ❌ `Store` is the storage API used everywhere; `contracts/mod.rs` and `runtime.rs` wire it in |
| Replace with direct typed repos | heavy refactor across the whole codebase |
| **Split into per-domain files** (`store_memory.rs`, `store_runs.rs`, …) | ✅ best long-term win: editing one domain recompiles one 300-line file, not 14k lines. Mechanical, low risk, but a real change requiring a validated rebuild |
| Delete the 167 stubs | only if no caller uses them; would need a `cargo check` to prove — and they are part of trait impls, so most cannot simply be removed |
| Turn the inherent facade into trait-only | would break call sites that use convenience methods not in traits |
| `codegen-units = 16` / `opt-level = 0` | already applied — got peak from 2,153 → 1,851 MB but did not change the fundamental cost |

---

## 7. Bottom line

`store.rs` is a 14k-line generated-style facade: one `Store` holding an
`Arc<Repositories>` of ~60 trait objects, implementing 56 repository traits with
1,523 async methods (167 of them unsupported stubs). It exists to give the rest of
Phoenix one stable storage API. It is correct and useful — but its monolithic shape
plus 1,523 async state machines makes it the single biggest compile-time and memory
hotspot in the workspace. Splitting it into per-domain modules is the highest-value
source change available, but it should only be done after the binary is working, in
a separate validated task.
