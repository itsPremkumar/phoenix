# Next Split Plan — Round 6

> **Status:** Proposed
> **Prepared:** 2026-11-23
> **Method:** rescanned all crates after the 297-file cleanup; only modules with ≤5 internal `crate::` references are candidates.

---

## 1. Current state

- 34 small crates already extracted; 297 original files deleted; `cargo check -p phoenix-cli --bin phoenix` green.
- Rescan found the previously-extracted modules now live in their own crates (their `crate::` refs are self-references — **do not re-split**).
- Genuine remaining candidates (new, declared, low coupling) are listed below.

---

## 2. Phase 1 — safe extractions (do first)

### 2.1 `phoenix-tui::render` → `phoenix-tui-render` (4,018 lines)
- **Declared:** yes. **External deps:** inspect `use` statements in `render/`.
- **4 `crate::` refs:** 3 are self-references (`crate::render::swarm_tiles`, `crate::render::memory_tiles`) — resolve locally once copied. 1 is `crate::style::color::rgb` → rewrite to `phoenix_tui::style::color::rgb` (parent already re-exports style if needed, or add a path dep on `phoenix-tui` — but check for cycles first; if `phoenix-tui` depends on render, the new crate must NOT depend back on `phoenix-tui`; instead copy the small `rgb` helper into the new crate).
- **Action:** copy → new crate → parent re-export → verify.

### 2.2 `phoenix-web::search` → `phoenix-web-search` (2,210 lines)
- **Declared:** yes.
- **5 `crate::` refs** → `crate::http`, `crate::feeds`, `crate::html`, `crate::search::{...}`.
- These reference parent-owned modules. Options: (a) copy the small support modules (`http`, `feeds`, `html`) into the new crate if self-contained, or (b) define a trait for `WebClient` and inject. If both cascade, **skip** and report.
- **Action:** inspect depth first; extract only if no cycle.

### 2.3 `phoenix-agent-terminal-ui::autocomplete` → `phoenix-tui-autocomplete` (2,052 lines)
- **Declared:** yes.
- **5 `crate::` refs:** most are self-references (`crate::autocomplete::fuzzy_file_search`) and test-only (`crate::theme`, `crate::width`). Tests can be adjusted to use local copies or conditional imports.
- **Action:** copy → new crate → re-export → verify.

### 2.4 `phoenix-provider-types::canonical` → `phoenix-provider-types-canonical` (1,752 lines)
- **Previously skipped** due to a real cycle: `canonical` needs `crate::base::{ConfigKey, ProviderMetadata}` and `crate::conversation::token_usage::Usage`, while `base` imports from `canonical`.
- **New approach:** extract `base` + `conversation` primitives into a `phoenix-provider-types-foundation` crate first, have parent re-export them, then `canonical` depends on the foundation (not the parent). This is the foundation-crate pattern.
- **Action:** foundation first, then canonical. If foundation itself cascades, skip.

---

## 3. Phase 2 — foundation refactors (higher risk)

| Target | Why it needs foundation first |
|---|---|
| `phoenix-storage-surrealdb::repositories/` (39.7k lines, 710 refs) | depends on `error`, `engine`, `contracts` — extract those first |
| `phoenix-storage-surrealdb::compat/` (14.5k) | `use crate::*`, dozens of repository traits |
| `phoenix-superagent::{storage,tools,engine}` | hard cycles between them and parent modules |
| `phoenix-agent-terminal-ui` big views (`session_ui`, `agents_view`, `view`, `editor`, …) | mutually coupled; would need moving the whole TUI |
| `phoenix-api::{integrations,company,parity}` | need `router_with_extras`, `workforce`, private helpers in kernel |

**Do only after Phase 1 is green and committed.**

---

## 4. Explicitly NOT planned

- `swiftide-indexing::transformers` — deep proc-macro coupling; reverted earlier.
- `phoenix-agent::selfheal` — dead code (not declared anywhere).
- Already-extracted crates' own modules — no re-splitting.
- Seed files, tests fixtures, config data — out of scope for splitting.

---

## 5. Execution rule (per extraction)

```
[ ] verify module declared in parent + count crate:: refs
[ ] copy files to new crate; create Cargo.toml with exact deps
[ ] rewrite parent-only crate:: refs (copy small helpers if needed — no cycles)
[ ] add workspace member + dep; parent re-exports under historical path
[ ] cargo check -p <new crate>  (fast)
[ ] cargo check -p phoenix-cli --bin phoenix  (batch of 2-3)
[ ] commit
[ ] only then delete originals (per ORIGINAL_FILE_CLEANUP_PLAN.md)
```

---

## 6. Gate

Every phase ends with `cargo check -p phoenix-cli --bin phoenix` exit 0 before commit.

---

## 7. Decision needed

Start with **Phase 1** (`render` → `autocomplete` → `search` → provider-types foundation/canonical), or go straight to the high-value foundation refactors in Phase 2?
