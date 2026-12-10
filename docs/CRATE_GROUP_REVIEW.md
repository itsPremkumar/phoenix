# CRATE-GROUP REVIEW — what actually needs merging (content-based verdicts)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Survey evidence: Cargo.toml descriptions, source line counts, module surfaces, and
reverse-dependency graphs for every member of the 11 confusingly-named groups
(script: `.tmp/group_survey.py`). "used-by 0" = no workspace member depends on the crate.

## VERDICT TABLE

| # | Group | Findings | Verdict |
|---|---|---|---|
| 1 | **Spill** | `phoenix-spill` crate (519 ln, "spill storage seam", **used-by 0**) + `phoenix-tools/src/spill.rs` (239 ln, the live tool) are **independent implementations** (no reference between them) | 🔀 **MERGE (F8)** — absorb the crate's storage seam into the live tool module; retire the orphaned crate |
| 2 | **TUI ×2** | `phoenix-tui` = 20k-ln FRAMEWORK (style/theme/renderer/permissions, used by cli); `phoenix-agent-terminal-ui` = 112k-ln APP **with its own [[bin]]** that maps onto tui's palette | ✅ keep — correct framework/app layering, not duplication |
| 3 | **Config/Settings** | `phoenix-config` = 8k typed config core (used-by **15**); `phoenix-settings` = 518 schema-driven settings FORMS (**used-by 0**) | ✅ keep — different layers; settings is staged/dormant |
| 4 | **Contracts split** | `phoenix-contracts` (804: operator-UI shapes, used-by api) vs `phoenix-agent-types` (11k agent domain/wire, used-by 3) vs `phoenix-sdk-types` (2,968 incl. the 211-derive custom_requests, **used-by 0**) | ✅ keep — three vocabularies for three consumers; sdk-types is staged/dormant |
| 5 | **Runtime ×2** | `phoenix-runtime` = app lifecycle/supervision/transport (used-by 4); `phoenix-agent-runtime` = provider-agnostic agent-loop primitives (**used-by 0**, "staged") | ✅ keep — different layers; agent-runtime staged |
| 6 | **Company ×2** | `phoenix-company` (domain, used-by 4) ← `phoenix-company-workspace` depends on it (used-by 2) | ✅ keep — proper layering (workspace builds on company) |
| 7 | **Subagent ×2** | `phoenix-subagents` (14.6k budgets/lifecycle/lineage, used-by 2) vs `phoenix-subagent-control` (578 control-plane tools, **used-by 0**) | 🔀 **MERGE (F9)** — absorb the control plane into the subagents plugin |
| 8 | **Workflow ×2** | `phoenix-workflow` (14.3k typed IR, **used-by 0**) + `phoenix-workflow-js` (2.4k rquickjs runtime, **used-by 0**) | ✅ keep as a pair — engine + JS binding companions; needs ACTIVATION (the known platform gap), not merging |
| 9 | **Env ×2** | `phoenix-environments` (1k tool-facing exec environments, used-by config+tools) vs `phoenix-durable-env` (308 ProcessEnv impl of the durable ExecutionEnv contract, used-by durable-plugin) | ✅ keep — different layers; optional cosmetic rename `durable-env → durable-exec-env` |
| 10 | **Scheduling cluster** | LIVE: `phoenix-scheduler` (6.2k durable jobs+cron, used-by 5), `phoenix-recipes` (4k, used-by 3), `phoenix-pipeline` (1.1k — actually the agent-runtime **hook** pipeline, used-by agent). ORPHANED: `phoenix-workflow`, `phoenix-jobs` (609 job-registry tools), `phoenix-lane` (5.9k lane registry+runtimes) | ✅ keep live set; ⚠️ `phoenix-pipeline` is a MISNOMER (it's hooks, and collides conceptually with governance's `phoenix-hooks` — different layers though) → rename candidate `phoenix-agent-hooks`; jobs/lane/workflow join the ACTIVATION roadmap (and `phoenix-jobs` vs scheduler overlap must be resolved at activation) |
| 11 | **Jobs/Journal** | `phoenix-jobs` (609 background job tools, **used-by 0**) vs `phoenix-journal` (742 work journal + receipts, used-by tools — LIVE, SurrealDB-backed) | ✅ keep — different capabilities; jobs is dormant (see #10) |

## MERGES ACTUALLY NEEDED (2, both small)

**F8 — spill:** `phoenix-spill` (orphaned, 519 ln) → `phoenix-tools` spill module (live, 239 ln).
Compare the two seam APIs; keep the tool's live surface, port any seam logic (session-scoped
bounded artifact persistence) behind it, then retire the crate from members.
**F9 — subagent control:** `phoenix-subagent-control` (orphaned, 578 ln) → `phoenix-subagents`
plugin (14.6k, used-by 2). Port the roster/message/interruption tools into the subagents
plugin's tool surface, then retire the crate.

## RENAME CANDIDATES (cosmetic, batch later — zero behavior)
- `phoenix-pipeline` → `phoenix-agent-hooks` (it IS a hook pipeline; frees "pipeline")
- `phoenix-durable-env` → `phoenix-durable-exec-env` (disambiguates from environments)

## ORPHANED-CRATE INVENTORY (used-by 0 — staged/dormant, compiled only under `--workspace`)
`phoenix-spill` · `phoenix-subagent-control` · `phoenix-jobs` · `phoenix-lane` ·
`phoenix-workflow` · `phoenix-workflow-js` · `phoenix-settings` · `phoenix-sdk-types` ·
`phoenix-agent-runtime` (+ `phoenix-agent-terminal-ui` is a leaf BINARY, not orphaned).
These are the platform's staged capability set: each needs an ACTIVATION decision
(consume it, or park it) — merging them into live crates only makes sense for spill
and subagent-control, whose live counterparts exist.

## Execution order
**F8 IMPLEMENTED (eb2a946)**: spill seam moved verbatim into phoenix-tools/src/spill_store.rs; phoenix-spill removed from members and deleted. **F9 IMPLEMENTED (6bb490f)**: control plane moved verbatim into phoenix-subagents/src/control.rs (+plugin-sdk/thiserror/uuid edges); phoenix-subagent-control removed and deleted. Remaining: rename batch (cosmetic, post-green). Workspace is now 130 crate folders (was 132).
