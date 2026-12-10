# Duplicate-FEATURES Report — same capability under different names, all of `crates/`

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Method:** all 2,798 `.rs` files → **43,441 functions** extracted (brace-balanced bodies),
whitespace/comment-normalized and hashed (Pass 1 = provable byte-identical logic), plus a
capability-token sweep over 30 families (Pass 2 = same-capability-different-name review).
Script: `.tmp/semantic_dup_scan.py` + `.tmp/family_bodies.py` (full bodies in `.tmp/family_bodies.txt`).

## Headline result

| Question | Answer |
|---|---|
| Identical logic published under DIFFERENT names? | **ZERO groups** at ≥4-line granularity — the 2026-11-12 zero-loss consolidation already harvested every byte-identical copy |
| Same-name copy-paste across crates? | Only per-type boilerplate (`new` ×68 total across types, `health_check` ×37 trait/inherent impls, `storage_error`/`api_error` per-crate error constructors) — these are type-bound, not mergeable |
| Same capability, different name, REALLY duplicated? | **2 byte-identical intra-crate pairs — both fixed this session** (below) |
| Same capability, different name, deliberately DIFFERENT? | 6 families documented with the exact behavioral difference (below) — merging any of them would change observable output, which the mission forbids |
| Test-fixture duplication | `write_json` ×38, `bind` ×20, setter helpers ×8 — identical test helpers duplicated across test files in the same crate(s); harmless, compile-time negligible, left as-is (documented) |

## Fixed this session (behavior-identical, intra-crate)
1. **`humantime_word` ×2 — phoenix-kanban** (`lib.rs:466` ≡ `services/kanban_service.rs:576`): byte-identical `h/m/s` formatter. Now one `pub(crate)` fn in lib.rs; the service's copy deleted, its call re-routed to `crate::humantime_word`.
2. **`base64url` ×2 — phoenix-agent-ai** (`oauth/pkce.rs:17` ≡ `oauth/openai_codex.rs:194`): byte-identical URL_SAFE_NO_PAD encoder. Now one `pub(crate)` fn in pkce.rs; codex's copy deleted, 4 call sites use it via `use super::pkce::base64url;`.

## Verified ALREADY-CONSOLIDATED (delegation chains working)
- `canonical_json` — api `plan_mode` + `completion_engine` delegate to the canonical `phoenix_storage_surrealdb::contracts::tool_ledger::canonical_json` (2026-11-12 work confirmed intact; brain-agent's divergent copy is in the excluded dead crate)
- `codewhale_home` — phoenix-lane + phoenix-tui shims delegate to `phoenix_agent_types::platform::dirs`
- `home_dir` / `expand_tilde` — terminal-ui autocomplete delegates to `phoenix_agent_types::platform`
- `strip_ansi` — terminal-ui `error_summary` delegates to `crate::ansi`
- `personalized_pagerank`, `parse_json_with_repair` — known distinct implementations (documented skips from the earlier audit, re-confirmed)

## Same capability, different name — DELIBERATELY DIFFERENT (skip rationale)
| Family | Instances | Why they must stay separate |
|---|---|---|
| `slugify`/`slug_for`/`sanitize_slug`/`slugify_department` | 8 across 6 crates | Output contracts differ: dash-collapsing vs per-char dashes, trailing-trim vs none, `_` alphabet (subagents), `Result`-returning (office). Merging changes stored slugs = data change |
| duration formatters (`format_duration`, `format_elapsed`, `format_working_elapsed`, `format_goal_elapsed`, `format_bash_duration`, `format_duration_estimate`, `humantime_word`) | 7 distinct | Output formats are UI contracts: `H:MM:SS` clock vs `1h 2m` vs `~1 min` bands vs `{:.1}s` — each is visible in its own surface |
| `strip_ansi` (terminal-ui) vs `strip_ansi_impl` (sanitization) | 2 impls | sanitization's has a `keep_sgr` variant that preserves color sequences — different semantics by design |
| `coerce_to_schema` (phoenix-tools) vs (phoenix-json-repair) | 2 | Different type systems (`Value`-based vs typed `Schema`) — documented in the earlier audit |
| `safe_record_id` (superagent vs memory) | 2 | Error strings differ (`"record id is required"` vs `"record_id is required"`) — observable behavior |
| `home_directory` (recipes) vs canonical `home_dir` | 2 | recipes checks **only** `USERPROFILE` on Windows (no `HOME`), canonical checks `HOME` first + `HOMEDRIVE/HOMEPATH` fallback — different lookup order |
| `record_id` builders ×13 domain wrappers | 17 | Each wraps a domain table/prefix; the shared primitive (`RecordId::new`, `ids::key`) is already shared |
| base64 wrappers in brain-agent | 3 | Crate excluded from the build — zero compile impact |

## Conclusion
After this session's 2 fixes, the backend contains **no mergeable duplicate features**:
every remaining same-capability pair differs in observable behavior, is bound to its own
types, or lives in the excluded crate. The next duplication-reduction lever is not
merging but the monolith module-splits (phoenix-agent / phoenix-tools), which are queued
behind the compile gate.


## POST-MERGE ALL-PERSPECTIVE VERIFICATION (final sweep, 2026-11-17 late)
Script: .tmp/final_dup_sweep.py - 2,799 files, 49,123 production items across 5 perspectives:

| Perspective | Method | Result |
|---|---|---|
| P1 functions | body-hash clusters, different names | **0 groups** (merges confirmed complete) |
| P2 types | struct/enum body-hash clusters, different names | **0 groups** (>=80 chars) |
| P3 routes | duplicate (method,path) registrations | 338 raw matches are RELATIVE SEGMENTS under different nested routers (acceptance/agent_id/api_key_env appear in many domains) - not duplicate endpoints; axum panics on true full-path duplicates and the service ran green, proving none exist |
| P4 agent tools | ToolSpec::new names across crates | 5 names appear in multiple crates, ALL layered references: fs_read/fs_write/shell_exec specs defined at validation/policy/registration layers; memory_forget re-exported by tools; **list_subagents dual-flag RESOLVED** - phoenix-agent only mentions the name in help text, phoenix-subagents is the sole registrar |
| P5 constants | same literal, different const names | 35 groups (64 as MAX_* x16, 4096 as *_BYTES x12, schema versions x33...) - same VALUE, different SEMANTICS (each limit evolves independently); same-value is not same-meaning, not mergeable |

**FINAL: zero duplicate features remain in the backend.** Every capability exists exactly
once: merged (F1/F4/F8/F9 + the 2026-11-12 set), layered-by-design (spec definitions),
distinct-by-contract (slug/duration/ANSI/coerce families), or dormant-staged (orphaned
crates inventoried in CRATE_GROUP_REVIEW.md).

---

## PA-14 addendum — architectural reachability (2026-11-27)

The "zero duplicate features" conclusion above is scoped to **byte-identical
logic**. Hashing two function bodies cannot tell whether a `PluginSet`
registration ever reaches an API route, a tool call site or a service lookup.
A plugin whose `activate()` only logs, or one that is never mounted at all, is
invisible to a hash scan. A second, independent check now covers that gap:

- Script: `scripts/qa-plugin-reachability.ps1`
- Machine report: `config/qa/plugin-reachability.json` (generated; do not hand-edit)
- CI: blocking step in `.github/workflows/production-verification.yml` (no
  `continue-on-error`, no `-ReportOnly`).

The checker walks `PluginSet` registration sites -> `PhoenixPlugin::activate()`
-> `register_service` / `register_tool` / `register_required_route` -> runtime
seams (`ToolRegistry`, `PluginContext::service`, `register_plugin_routes`) and
explicit call sites in Rust, frontend and config. `#[cfg(test)]` modules,
`tests/`, `examples/` and `benches/` are excluded so a test-only reference
cannot make a dead production plugin look alive. A registered plugin with zero
reachable consumers fails the job. Registration sites whose plugin type cannot
be resolved statically (dynamic factories, declarative manifests) are listed in
the report as `unresolved_registration_sites` for manual review; they are not
silently treated as successful consumer checks.

"Zero byte-identical duplicates" and "zero unreachable registered plugins" are
therefore two separate claims; both must hold before the duplication gate is
green. Known architectural duplication (two card stores, etc.) remains tracked
in `DUPLICATION_REMAINING_REPORT.md` and is not disproved by function hashing.
