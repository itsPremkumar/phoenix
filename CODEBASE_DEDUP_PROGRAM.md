# CODEBASE DEDUP PROGRAM — every crate, one by one (the swarm playbook, industrialized)

**Proven playbook** (validated on phoenix-swarm, `623a8aa`): per-crate body-hash scan →
classify groups (identical bodies / divergent bodies / trivial accessors) → extract shared
module or delegate to an existing canonical → golden/behavior preserved → commit per crate
→ rescan = 0.

**Sizing evidence** (script: `.tmp/crate_dedup_sizing.py`, current tree):
- **`diffName = 0` in EVERY crate** — no identical-bodies-different-names anywhere
- Same-name-same-body groups within crates (the real targets): terminal-ui **88**,
  brain-agent 42 (excluded crate — skip), **storage-surrealdb 29**, tui 25,
  **agent-ai 24**, models 17, superagent 17, memory 10, api 8, agent 6, harness 5,
  provider-types 4, cli 3, evolution 3, security/telemetry/orchestrator/subagents 2
- Workspace patterns: `now_rfc3339`-family in **158 files / 36 crates**; surreal
  `check().take(0)` lifts in 3 crates; uuid-mint helpers in 8 crates

## Verified real duplicates (sampled bodies, ≥150 chars, inspected by eye)

### W1 — `phoenix-storage-surrealdb` (29 groups; biggest single win)
- **`key(RecordId)`/`key(RecordIdKey)` → String: 13 copies** across repository files
  (agent_message:54, bot:193, swarm:149, approval:27, automation:85, proactive:500,
  context_windows:71, identity:83, delegation:56, session_search:373 …) — one canonical
  `record_key` in a shared `repositories/common.rs`
- `optional_text(Option<&str>) -> Value` ×2 (delegation:255, scorecard:71)
- `parse_datetime` ×2 (core:681, memory:1890), hex-key encoder ×2 (capability:89, learning:65)
- **`RecallWeights` struct ×2** (memory_substrate.rs:509 + recall.rs:17 — identical, same
  name) → one definition, re-exported
- Home: new `src/repositories/common.rs` (crate-local, no new deps)

### W2 — `phoenix-agent-ai` oauth cluster (24 groups; ~200 lines deduped)
`oauth/anthropic_callback.rs` vs `oauth/callback.rs` share SEVEN identical helpers:
`request(port,target)`, `read_request_head`, `write_response`, `escape_html`,
`query_param`, `cancel_aware_sleep`, `parse_authorization_input` → one
`oauth/http_util.rs`. Plus: `resolve_cache_retention` ×2 (openai_responses + bedrock),
`to_json` (anthropic vs openai_completions — verify providers' shapes before merging),
test-only `sse_body`/`assert_no_empty_ids` → `providers/test_support.rs` (cfg(test)).

### W3 — timestamp sweep (158 files / 36 crates)
`now_rfc3339()` + `add_secs_rfc3339` + inline `Utc::now().to_rfc3339()` → canonical
`phoenix_utils::time::{now_rfc3339, add_secs_rfc3339}`; per-crate delegates. Pure
one-liners, behavior identical; done in batches of ~6 crates per commit.

### W4 — `phoenix-agent-terminal-ui` (88 groups)
Mostly micro-helpers duplicated between sibling view files (`hint` ×2, `tiny_png` ×2 …).
Classify all 88 (≥150 chars) → crate-local `ui_util.rs` consolidation. Highest churn of
the program (133k-line crate) — done last, one commit per view-family.

### W5 — per-crate passes (models 17, superagent 17, memory 10, api 8, agent 6, cli 3, evolution 3, provider-types 4)
Same protocol; each crate classified → merge or document-as-distinct.

### W6 — uuid-mint helpers (8 crates) → `phoenix_core::ids::mint_short(prefix)`
`AgentId::mint`-style helpers (`agent-{hex12}` patterns) across lane/jobs/subagents/
storage/security/durable-core → one canonical with per-crate prefix parameters.

## Exclusions (honest)
`brain-agent` (workspace-excluded) · `graph-engine/vendor/*` (vendored third-party) ·
bodies < 150 chars (accessor noise) · distinct-by-contract families (already documented in
DUPLICATE_FEATURES_REPORT.md) · the surreal `upsert` pair in swarm (diverged bodies).

## Per-crate protocol (every unit)
1. Scan (body-hash ≥150 chars) → 2. Classify each group: identical / divergent / accessor
→ 3. Merge identical into a crate-local shared module or an existing canonical (dep-edge
check first) → 4. Golden-keep: all existing tests untouched must stay green → 5. Rescan
= 0 remaining groups → 6. ONE commit per crate: `refactor(<crate>): dedup — <N> groups`.
Never touch: public signatures, behavior, test assertions.

## Execution order & machine state
Scans are read-only — W1/W2 bodies already extracted. Implementation starts on PHASE1
green (pipeline armed; build12 on phoenix-api), one commit per crate, W1 → W2 → W3 →
W6 → W5 → W4. Estimated total: ~1,500 duplicated lines removed, ~350 canonical lines
added, zero behavior change.


## EXECUTION STATUS (2026-11-18)
| Wave | Status | Commit |
|---|---|---|
| W1 storage | ✅ DONE — 19 record-key copies + optional_text/parse_datetime/hex + RecallWeights -> repositories/common.rs; probe = 0 remaining | 7c2af49 + 02775b2 |
| W2 agent-ai oauth | ✅ DONE — oauth/http_util.rs; 18 swaps; cancel message parametrized; percent_decode verbatim | 4b9cd9a |
| W3 timestamps | ✅ DONE — phoenix_utils::time::now_rfc3339; memory delegates; lane keeps its Secs-precision contract | b9792ee |
| W5b orchestrator | ✅ DONE — flow.rs uses graph.rs's pub(crate) collect_paths + const | 11d2d89 |
| W6 short_id | ✅ DONE — phoenix_core::ids::short_id(prefix, len); lane/jobs/subagents/company_os delegates (durable-core v7 + security signing stay) | 11d2d89 |
| W5c provider-types | ✅ DONE — formats/test_support.rs contract tests (databricks + openai delegates) | 6c97fcd |
| W5a models fetch_supported_models | ⏸ deferred — trait methods on provider structs; merge needs an async-future-parameterized base helper; compile-gated | — |
| W4' terminal-ui harness | ⏸ deferred — the identical serve methods are METHODS on per-file mock-socket harness structs; consolidation = restructure the test architecture into tests/common/mod.rs across ~10 files; compile-gated | — |
