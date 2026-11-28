> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Continued Crate Split Plan — Dependency-Ordered

> **Status:** Proposed
> **Prepared:** 2026-11-23
> **Prerequisite:** the `cargo check` now running must finish green before starting Phase 1.

---

## 1. What is already done

| New crate | Modules extracted | Lines |
|---|---|---:|
| `phoenix-storage-artifacts` | `artifact/`, `checkpoint/` | 786 |
| `phoenix-superagent-core` | `graph/`, `memory/`, `domain/`, `plugins/`, `a2a/` | 1,888 |
| `phoenix-memory-brain` | `brain/`, `epistemics/` | 2,086 |
| **Total** | | **~4,760** |

All follow the safe pattern: files copied, new crate in workspace, parent re-exports under historical paths, originals left on disk. No feature removed.

---

## 2. Why the remaining modules need a different approach

Simple "copy + re-export" works only for modules with **zero or near-zero `crate::` references**. The remaining large modules are coupled:

| Module | Lines | `crate::` refs | Blocking dependency |
|---|---:|---:|---|
| `phoenix-api/routes/*` (all families) | 96,804 | high | `AppState` from parent |
| `phoenix-storage-surrealdb/repositories/` | 39,729 | 710 | `Store`, row types, traits |
| `phoenix-storage-surrealdb/compat/` | 14,468 | high | repositories + store |
| `phoenix-agent-ai/providers/` | 21,931 | high | `types`, `utils_inner`, `models_generated` |
| `phoenix-agent-ai/oauth/` | 4,284 | 8 | `models_generated`, `providers`, `utils_inner` |
| `phoenix-memory/cognition_engine/` | 11,072 | high | substrate, records |
| `phoenix-memory/letta/` | 5,183 | 77 | substrate, lifecycle jobs |
| `phoenix-memory/structures/` | 1,106 | 10 | `lifecycle_jobs` |
| `phoenix-superagent/engine/` | 11,848 | high | decisions, orchestrator, storage |
| `phoenix-superagent/tools/` + `storage/` | 5,322 | 30 / 47 | domain, store |

A file move alone would create a circular dependency (new crate depends on parent, parent re-exports new crate). Each must first have its shared types extracted into a **foundation crate** that both can depend on.

---

## 3. The pattern: foundation crates first

For each family, the order is always:

```
1. Extract shared types/traits into phoenix-*-foundation
2. Make parent depend on foundation + re-export its types
3. Extract the feature module into phoenix-*-<feature>
   (depends on foundation, NOT on parent)
4. Parent depends on the feature crate + re-exports it
5. cargo check after each step
```

This keeps every step compilable and every historical import path valid.

---

## 4. Phase 1 — `phoenix-api` foundation + route families

**Goal:** split the largest shipping crate (111,937 lines) without breaking the 154-endpoint contract.

### Step 1.1 — `phoenix-api-state` foundation
1. Identify `AppState` and the types it owns (`ServerConfig`, repositories, caches, registries).
2. Create `phoenix-api-state` with those types; dependencies only on contracts/storage primitives.
3. In `phoenix-api`, replace local definitions with `pub use phoenix_api_state::*`.
4. Gate: `cargo check -p phoenix-api`.

### Step 1.2 — route family crates (one per commit)
In this order (smallest first):
1. `routes/governance/` (1,919) → `phoenix-api-governance`
2. `routes/evolution/` (2,824) → `phoenix-api-evolution`
3. `routes/core/` (5,225) → `phoenix-api-core`
4. `routes/cognitive/` (7,855) → `phoenix-api-cognitive`
5. `routes/execution/` (8,245) → `phoenix-api-execution`
6. `routes/collaboration/` (10,223) → `phoenix-api-collaboration`
7. `routes/integrations/` (11,110) → `phoenix-api-integrations`
8. `routes/company/` (17,224) → `phoenix-api-company`

Each route crate depends on `phoenix-api-state` + shared `api_error_json` helper. `phoenix-api` re-exports each family under `routes::<family>`.

**Gate per step:** `cargo check -p phoenix-api`, then the 154-endpoint probe after all eight.

### Step 1.3 — parity mirror
`routes/parity/` (32,098) → share types with existing `phoenix-api-parity`; keep both crates, make parity generation authoritative.

---

## 5. Phase 2 — `phoenix-storage-surrealdb` repositories

**Goal:** split 39,729-line `repositories/` module into domain crates.

### Step 2.1 — `phoenix-storage-records`
1. Move row types (`MemoryRow`, `TaskRow`, `ConversationRow`, `MessageRow`, `ThreadRow`, `RunRow`, `AuditRow`, `UsageRow`) into a new `phoenix-storage-records` crate.
2. Parent re-exports them; `records/` module re-exports from the new crate.
3. Gate: `cargo check -p phoenix-storage-surrealdb`.

### Step 2.2 — repository crates by domain
Extract in dependency order:
1. `repos-audit` (smallest)
2. `repos-usage`
3. `repos-identity`
4. `repos-task`
5. `repos-memory`
6. `repos-unification` (largest; last)

Each depends on `phoenix-storage-records` + `phoenix-core`, never on the parent store. The parent keeps `Arc<dyn ...>` fields typed by traits from these crates.

**Gate per step:** `cargo check -p phoenix-storage-surrealdb` + storage tests.

### Step 2.3 — `compat/` (14,468 lines)
After repositories are extracted, `compat/` becomes a thin adapter layer; move it to `phoenix-storage-compat`.

---

## 6. Phase 3 — `phoenix-agent-ai`

### Step 3.1 — `phoenix-ai-types`
Extract `types/`, `models_generated/`, and shared error types into a foundation crate. Parent re-exports.

### Step 3.2 — `phoenix-ai-utils`
Extract `utils_inner/` (2,979) — depends only on `phoenix-ai-types`.

### Step 3.3 — `phoenix-ai-oauth`
Extract `oauth/` (4,284) — depends on `phoenix-ai-types` + `phoenix-ai-utils`.

### Step 3.4 — `phoenix-ai-providers`
Extract `providers/` (21,931) last — depends on all three foundations.

**Gate each step:** `cargo check -p phoenix-agent-ai`.

---

## 7. Phase 4 — `phoenix-memory`

### Step 4.1 — `phoenix-memory-foundation`
Extract shared substrate traits and row types used by `lifecycle_jobs`, `structures`, `letta`, and `cognition_engine`.

### Step 4.2 — extraction order
1. `structures/` (1,106) → `phoenix-memory-structures`
2. `lifecycle/` + `lifecycle_jobs/` (5,635) → `phoenix-memory-lifecycle`
3. `letta/` (5,183) → `phoenix-letta`
4. `cognition/` (1,682) → `phoenix-memory-cognition`
5. `cognition_engine/` (11,072) → `phoenix-cognition-engine`

**Gate each:** `cargo check -p phoenix-memory` + memory tests.

---

## 8. Phase 5 — `phoenix-superagent` remainder

After foundation crates from Phases 1–4 exist:
1. `storage/` (2,479) + `tools/` (2,843) → `phoenix-superagent-storage`
2. `engine/` (11,848) → `phoenix-superagent-engine` (last)

---

## 9. Phase 6 — desktop-only crate (lowest priority)

`phoenix-agent-terminal-ui` (106,107 lines, **not in CLI build**) can be split at leisure:
- `keybindings/` (842, already clean) → `phoenix-tui-keybindings`
- `session_ui/`, `agents_view/`, `view/`, `editor/`, `tool_card/`, `interactive/`, `custom_message/`, `snapshot/` → separate crates

No CLI build impact; do only after shipping crates are done.

---

## 10. Verification gates (every step)

1. `cargo check -p <parent crate>` — must be green
2. `cargo check -p phoenix-cli --bin phoenix` — after each phase
3. `cargo test -p <parent crate> --lib` — no behavior change
4. 154-endpoint probe — after Phase 1
5. `git diff --check` — no accidental deletions

---

## 11. Non-destructive guarantee

- No file, module, type, trait, endpoint, or feature is deleted.
- Every parent continues to re-export all moved items under original paths.
- Original source files stay on disk.
- Each step is one commit, revertible with `git revert`.

---

## 12. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Circular dependency via re-export | High | Foundation crates first; feature crates never depend on parent |
| Trait object type identity breaks | High | Move traits and impls together into the same foundation crate |
| `AppState` extraction breaks middleware | High | Extract whole struct with all fields; re-export; one commit |
| Route registration changes | Medium | Keep `routes::<family>` paths; endpoint probe |
| build time temporarily worse | Low | More crates = more parallel units; `-j 2` on this RAM |

---

## 13. Effort estimate

| Phase | Estimate |
|---|---:|
| 1 — API state + routes | 12–20 h |
| 2 — Storage records + repos | 12–18 h |
| 3 — Agent AI | 6–10 h |
| 4 — Memory | 8–12 h |
| 5 — Superagent | 4–6 h |
| 6 — Desktop UI | 6–10 h |
| **Total** | **48–76 h** |

---

## 14. Decision needed

Confirm whether to proceed with **Phase 1 Step 1.1 (`phoenix-api-state`)** next. It is the prerequisite for splitting the largest crate, and it is the highest-value next move.
