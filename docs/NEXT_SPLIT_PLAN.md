# Next Split Plan — Round 7 (current + remaining)

> **Status:** Executing
> **Prepared:** 2026-11-23

---

## 1. Currently executing (commit after green)

**`phoenix-models/providers` → `phoenix-model-providers`** (14,922 lines, 25 files)
- Moved with `git mv` (history preserved as renames — confirmed in git status)
- All `crate::providers::*` refs are self-references (resolve locally)
- `lib.rs`: `pub mod providers;` + parent re-exports under historical path
- Fixed deps: futures 0.3, tracing, urlencoding, reqwest13 multipart/json
- `cargo check -p phoenix-model-providers` → exit 0 ✅
- Full CLI check running → commit when green

---

## 2. Remaining big crates/folders and feasibility

Already split into small crates (done): 35+ crates. What's left:

| Target | Lines | Feasibility | Plan |
|---|---:|---|---|
| `phoenix-api/routes` remainder (company, integrations, tail, parity) | ~60k | LOW — deeply coupled to private helpers | foundation refactor needed; high risk |
| `phoenix-storage-surrealdb/repositories` | 39,729 | LOW — 710 parent refs | foundation refactor needed |
| `phoenix-storage-surrealdb/compat` | 14,468 | LOW — 1,222 refs | skip |
| `phoenix-memory/cognition_engine` | 11,072 | MEDIUM — 357 refs | foundation refactor needed |
| `phoenix-superagent/engine` | 11,848 | LOW — cycles | skip |
| terminal-UI big views | 3-10k each | LOW — coupled | skip |
| `phoenix-localization` lib.rs | 7,416 | MEDIUM — data-heavy single file | split data (MessageId) from logic into separate crate |
| `phoenix-agent/lib.rs` | 15,283 | MEDIUM — monolithic file | split sections into modules first |
| `phoenix-tools/lib.rs` | 10,887 | MEDIUM | split sections |
| `phoenix-config/lib.rs` | 7,463 | MEDIUM | split default_* functions |

---

## 3. Next moves (in order, after current commit)

### Move 1 — `phoenix-localization` data split (best remaining ratio)
The lib.rs is 7,416 lines but mostly DATA:
- `MessageId` enum (lines 116-2760) — ~2,640 lines of pure data
- `ALL_MESSAGE_IDS` const (lines 2760-5398) — ~2,640 lines
- translation logic (lines 5398+) — ~2,000 lines

Plan:
1. Create `phoenix-localization-data` crate with the MessageId enum + ALL_MESSAGE_IDS + Locale enum
2. `phoenix-localization` depends on it and re-exports (`pub use`)
3. Translation logic stays in parent
4. `git mv` not applicable (single file split) — copy data into new crate, delete from parent
5. Verify + commit

Benefit: data change recompiles only the data crate; logic change recompiles only parent.

### Move 2 — `phoenix-config` defaults split
~200 `default_*()` functions in one 7,463-line lib.rs. Split into `defaults_*.rs` files in the same crate (no compile-speed benefit within crate) OR into a new `phoenix-config-defaults` crate if deps allow.

### Move 3 — `phoenix-agent` / `phoenix-tools` lib.rs sections
Monolithic files — would need section-by-section extraction. High effort.

---

## 4. Verification rule
Every move: `cargo check -p <newcrate>` → `cargo check -p phoenix-cli --bin phoenix` → commit.
No unnecessary code reshuffling — only move when it creates a real crate boundary.

---

## 5. Honest assessment
After 38+ crate extractions, the remaining large items are mostly deeply coupled. The localization data split (Move 1) is the best remaining candidate — clean data/logic boundary. Beyond that, further splits require significant refactoring with diminishing compile-speed returns.
