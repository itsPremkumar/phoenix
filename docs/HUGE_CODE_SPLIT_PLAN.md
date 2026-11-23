# Huge Files & Folders Split Plan — git mv, Safest First

> **Status:** Proposed
> **Prepared:** 2026-11-23
> **Method:** full rescan of remaining `.rs` files/folders after 35 extractions and 297 deletions.

---

## 1. Current state (measured)

### 1.1 Largest individual files

| Lines | File |
|---:|---|
| 15,283 | `phoenix-agent/src/lib.rs` |
| 10,887 | `phoenix-tools/src/lib.rs` |
| 9,166 | `phoenix-api/src/lib.rs` |
| 7,463 | `phoenix-config/src/lib.rs` |
| 7,416 | `phoenix-localization/src/lib.rs` |
| 5,581 | `phoenix-api/src/routes/company/apex.rs` |
| 5,070 | `phoenix-provider-types/src/formats/openai.rs` |
| 4,983 | `phoenix-storage-surrealdb/src/repositories/core.rs` |
| 4,528 | `phoenix-ai-types/src/models_generated.rs` |
| 4,528 | `phoenix-agent-ai/src/models_generated.rs` ← **duplicate, dead** |
| 4,312 | `phoenix-storage-schema/src/schema/mod.rs` |
| 4,208 | `phoenix-api/src/routes/company/workforce.rs` |
| 4,168 | `phoenix-api/src/routes/parity/completion.rs` |

### 1.2 Largest folders (lines / internal `crate::` refs)

| Lines | Refs | Folder | Status |
|---:|---:|---|---|
| 60,492 | 1,261 | `phoenix-api/src/routes` | remaining: company, integrations, parity, tail |
| 42,643 | 621 | `experimental/phoenix-brain-agent/tools` | **excluded from build** |
| 39,729 | 710 | `phoenix-storage-surrealdb/repositories` | high coupling |
| 32,145 | **14** | `phoenix-api-parity/routes` | **low coupling — good candidate** |
| 22,538 | 236 | `experimental/phoenix-brain-agent/shim` | excluded from build |
| 21,931 | 540 | `phoenix-ai-providers/providers` | already extracted crate |
| 15,451 | 111 | `phoenix-provider-types/formats` | medium candidate |
| 14,922 | 229 | `phoenix-models/providers` | medium candidate |
| 14,468 | 1,222 | `phoenix-storage-surrealdb/compat` | very high coupling |
| 11,848 | 203 | `phoenix-superagent/engine` | cycle risk |
| 11,072 | 357 | `phoenix-memory/cognition_engine` | high coupling |
| 10,151 | 287 | `phoenix-agent-terminal-ui/session_ui` | coupled to TUI |

---

## 2. Phase 0 — Remove confirmed dead duplicates (do first, no `git mv` needed)

These files were left behind by earlier extractions. Verified: **no `mod X;`, no `#[path]`, no include** — the parent re-exports from the new crates instead.

| File | Lines | Why dead |
|---|---:|---|
| `phoenix-agent-ai/src/models_generated.rs` | 4,528 | `pub use phoenix_ai_types::models_generated` |
| `phoenix-agent-ai/src/cache_pricing.rs` | 76 | re-exported from `phoenix-ai-types` |
| `phoenix-agent-ai/src/env_api_keys.rs` | 117 | re-exported |
| `phoenix-agent-ai/src/event_stream.rs` | 336 | re-exported |
| `phoenix-agent-ai/src/models.rs` | 106 | re-exported |
| `phoenix-agent-ai/src/types.rs` | 155 | re-exported |
| `phoenix-api/src/auth.rs` | 656 | `pub use phoenix_api_kernel::auth` |
| `phoenix-api/src/background_jobs.rs` | 177 | re-exported from kernel |
| `phoenix-api/src/http_security.rs` | 106 | re-exported from kernel |
| `phoenix-api/src/ownership.rs` | 157 | re-exported from kernel |
| `phoenix-api/src/workflow_executor.rs` | 379 | re-exported from kernel |
| `phoenix-provider-types/src/mcp_utils.rs` | 98 | not declared |

**Gate:** `git rm` these → `cargo check -p phoenix-cli --bin phoenix` → commit.

---

## 3. The `git mv` extraction workflow (use for every folder split)

This preserves file history (git records renames) and avoids copy-then-delete.

```
1. AUDIT (the step earlier scans missed)
   - list every `crate::` ref in the folder
   - CRITICAL: also check the module ROOT FILE (e.g. autocomplete.rs + autocomplete/)
   - if parent-only refs exist, identify small helper modules to move along
2. PREPARE new crate dir + Cargo.toml (exact deps from grep)
3. git mv <folder> -> <newcrate>/src/<module>       # preserves history
4. git mv <root file> -> <newcrate>/src/<module>.rs  # if module has a root file
5. rewrite parent-only crate:: refs in moved files
6. wire workspace member + dep; parent: `pub use <newcrate>::<module>;`
7. cargo check -p <new crate>   (fast, isolated)
8. cargo check -p phoenix-cli --bin phoenix (batch of 2-3 extractions)
9. commit                       # git shows R (rename) for moved files
10. NO separate deletion needed — git mv already removed originals
```

---

## 4. Category A — Huge FILES (monolithic `lib.rs`)

A single 10k-line file can't be `git mv`'d wholesale. Strategy:

### 4.1 `phoenix-api/src/lib.rs` (9,166 lines) — do first
1. Identify top-level sections (router builders, helpers, tests) via `fn`/`pub fn` boundaries.
2. Move cohesive groups into new files **inside the same crate** (`git mv` not applicable for file sections — use editor splits, but git still tracks the new files).
3. Keep `pub use` in lib.rs so all paths stay valid.
4. Then, once a section is a standalone file/folder, apply the folder workflow to extract it into a crate.
5. Gate: `cargo check -p phoenix-api` after each section move.

### 4.2 `phoenix-agent/src/lib.rs` (15,283), `phoenix-tools/src/lib.rs` (10,887)
Same approach. These are the biggest single files; section them into `agent_runtime/`, `tool_runtime/` modules first, then extract if clean.

### 4.3 `phoenix-config/src/lib.rs` (7,463)
Contains ~200 `default_*()` functions — naturally splittable into `defaults_*.rs` files inside the crate.

### 4.4 Duplicate `models_generated.rs` (4,528 ×2)
Already handled in Phase 0 — delete the dead copy in `phoenix-agent-ai`.

---

## 5. Category B — Huge FOLDERS (git mv)

Ranked safest-first:

### Tier 1 — low coupling, do first
| Folder | Lines | Refs | Plan |
|---|---:|---:|---|
| `phoenix-api-parity/routes` | 32,145 | **14** | Split into 3-4 route groups via `git mv`; this is a mirror crate (not in shipping build path except parity feature) — low risk |
| `phoenix-provider-types/formats` | 15,451 | 111 | Split by format (openai.rs 5,070 lines → own crate first) |
| `phoenix-models/providers` | 14,922 | 229 | Split declarative definitions into a data crate |

### Tier 2 — medium, needs small helpers moved along
| Folder | Lines | Refs | Plan |
|---|---:|---:|---|
| `phoenix-memory/cognition_engine` | 11,072 | 357 | Move with substrate helpers into a foundation crate |
| `phoenix-superagent/engine` | 11,848 | 203 | Move together with storage/tools (break cycle by moving all three as one crate first) |
| `phoenix-storage-surrealdb/repositories` | 39,729 | 710 | Split by domain only after `error`/`engine`/`contracts` foundation |

### Tier 3 — high coupling, do last or skip
| Folder | Lines | Refs | Why |
|---|---:|---:|---|
| `phoenix-storage-surrealdb/compat` | 14,468 | 1,222 | `use crate::*`, dozens of traits |
| `phoenix-api/routes` remainder | 60,492 | 1,261 | company/integrations/parity need private helpers |
| terminal-UI big views | 10k+ each | 200-300 | mutually coupled |

**Never split:** experimental brain-agent (excluded from build), already-extracted crates' own modules.

---

## 6. Safety rules

1. **Audit root files** — the autocomplete failure proved folders can have a root `.rs` file with hidden parent refs.
2. **No cycles** — new crate must never depend on its parent.
3. **git mv, not copy** — preserves history; no separate deletion commit needed.
4. **Batch checks** — `cargo check -p phoenix-cli --bin phoenix` after 2-3 extractions, not each (saves 15 min each).
5. **Deprecation shim** — parent keeps `pub use`, historical paths unchanged.
6. **Revert per commit** — each extraction is one commit.

---

## 7. Verification gates

- `cargo check -p <new crate>` → 0 errors
- `cargo check -p phoenix-cli --bin phoenix` → exit 0
- `git diff --check` clean
- `git status` shows `R` (renames), not `D`+`A`

---

## 8. Decision needed

Start with **Phase 0 (dead duplicate cleanup)** + **Tier 1 folder `phoenix-api-parity/routes`** (32k lines, only 14 refs — best ratio), then the big `lib.rs` files?
