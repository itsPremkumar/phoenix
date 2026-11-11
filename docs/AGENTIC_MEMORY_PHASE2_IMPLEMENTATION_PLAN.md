# Phoenix Agentic Memory — Phase 2 Complete Implementation Plan (Waves 8–13)

**Status:** Active implementation plan and architecture specification for Phase 2 of Phoenix Agentic Memory.  
**Target database:** SurrealDB 4 (`surrealdb = "=4.0.1"`).  
**Canonical record owner:** `phoenix-storage-surrealdb` (`memory_item`, `memory_blackboard`, `memory_parametric_registry`, and typed relation tables).

---

## 1. Executive Summary & Baseline

Waves 0–7 established the canonical SurrealDB 4 `MemorySubstrate` over `memory_item`, owner-scoped `MemoryRepository` methods, first-write reconciliation (`Skipped`, `Superseded`, `Uncertainty`, `Committed`), per-type `MemoryStrategy` presets (`Semantic`, `Episodic`, `Procedural`, `Preference`, `Prospective`, `Social`, `Spatial`, `Temporal`), the 7 native agent memory tools (`memory_remember`, `memory_recall`, `memory_context`, `memory_reflect`, `memory_forget`, `memory_upload`, `memory_inspect`), supervised lifecycle jobs (`dreamer`, `consolidator`, `forgetter`, `elaborator`, `reflector`), and `/api/memory/substrate/*` endpoints.

Phase 2 (**Waves 8–13**) closes the remaining runtime feedback loops and frontend control-plane gaps:

1. **Wave 8 — Durable Lifecycle Watermarks & Prospective Intention Dispatch:** Persist per-owner lifecycle watermarks in SurrealDB (`memory_blackboard` section `_lifecycle_watermark`) and transition due prospective intentions (`cron`, `event_match`, `threshold`) once surfaced so they do not re-fire indefinitely across restarts.
2. **Wave 9 — Grounded Model-Assisted Synthesis (`LifecycleSynthesizer` + `ClaimGrounder`):** Connect optional model-backed summarization to `dreamer`, `consolidator`, and `reflector` with mandatory `UNTRUSTED_PREFIX` framing and `ClaimGrounder` verification before committing synthesized records.
3. **Wave 10 — Unified Episodic & Sensory Promotion Pipeline:** Promote high-salience sensory frames (`SensoryBuffer`) and agent/subagent work milestones into canonical `memory_item` episodic records with secret redaction, byte budgets, and `source_kind` / `source_ref` provenance.
4. **Wave 11 — Closed-Loop Procedural Outcome & Failure-Lesson Linkage:** Track procedural memories recalled during runs, update `success_count` / `failure_count` and Laplace-smoothed confidence via `record_procedure_outcome`, and automatically record linked negative/failure recovery lessons when a procedure repeatedly fails (`failure_count >= 3` and `success_ratio < 0.25`).
5. **Wave 12 — Swarm Corroboration Auto-Promotion & Blackboard Clear/Stream API:** Automatically invoke `promote_if_corroborated` when distinct agents corroborate an `experiential` record in `POST /api/memory/substrate/{record_id}/corroborate`, and expose tombstone-safe section clearing (`DELETE /api/memory/substrate/blackboard/{section}`) and SSE streaming (`GET /api/memory/substrate/blackboard/{section}/stream`).
6. **Wave 13 — Frontend Memory Control Plane Parity (`apps/frontend`):** Wire `apps/frontend/src/lib/memory.ts` and `apps/frontend/src/components/sections/MemorySection.tsx` to all `/api/memory/substrate/*` endpoints (interactive Remember/Reconcile, Preset Recall, Forget, Corroborate, Procedural Outcome, Blackboard, Due Intentions, and Parametric Registry).

---

## 2. Architecture Boundaries & Invariants

- **Single Durable Store:** All canonical memories remain in `memory_item` inside `phoenix-storage-surrealdb`. No new tables or competing stores are introduced; lifecycle watermarks use the existing owner-scoped `memory_blackboard` infrastructure under the reserved `_lifecycle_watermark` section.
- **Strict Owner & Workspace Isolation:** Every read, write, edge traversal, corroboration, outcome update, and watermark operation requires an explicit `owner_id` predicate.
- **Untrusted Evidence Boundary:** Retrieved memory text is always framed with `UNTRUSTED_PREFIX` and never treated as instructions. Synthesized beliefs and reflections must pass `ClaimGrounder` verification against their source records or fall back to deterministic extractive text.
- **G3 SurrealQL Containment:** All SurrealQL statements stay inside `phoenix-storage-surrealdb`. Higher crates (`phoenix-memory`, `phoenix-api`, `phoenix-cli`) interact strictly through `MemorySubstrate` and `MemoryRepository`.
- **Backward Compatibility:** Every new `serde` struct field carries `#[serde(default)]` so existing stored rows and requests deserialize without migration breakage.

---

## 3. Wave-by-Wave Specification

### Wave 8: Durable Lifecycle Watermarks & Prospective Intention Dispatch
- **Files:**
  - `crates/platform/storage/phoenix-storage-surrealdb/src/memory_substrate.rs`
  - `crates/plugins/memory/phoenix-memory/src/lifecycle_jobs/runner.rs`
  - `crates/hosts/phoenix-cli/src/server/serve.rs`
- **Behavior:**
  - `LifecycleWatermark` records `owner`, `workspace`, `last_pass_at`, `passes_completed`, `last_dispatched_intentions`, and the latest summary counts in `memory_blackboard` (`section = "_lifecycle_watermark"`, `key = workspace`).
  - During `run_owner_pass`, due prospective intentions returned by `substrate.due_intentions(owner, &now)` are collected into `dispatched_intention_ids` and transitioned to `state = "derived"` via `substrate.set_state(owner, &intention.id, "derived")` so one-shot due intentions are surfaced once and marked complete.
  - `LifecyclePassReport` includes `#[serde(default)] pub dispatched_intention_ids: Vec<String>` and `#[serde(default)] pub watermark_saved: bool`.

### Wave 9: Grounded Model-Assisted Synthesis (`LifecycleSynthesizer` + `ClaimGrounder`)
- **Files:**
  - `crates/plugins/memory/phoenix-memory/src/lifecycle_jobs/runner.rs`
- **Behavior:**
  - Introduce `LifecycleSynthesizer` trait (`synthesize_summary(&self, topic: &str, sources: &[String]) -> Option<String>`) and `GroundedExtractiveSynthesizer` / `run_owner_pass_with_synthesizer`.
  - Before accepting any synthesized insight or summary, verify it with `ClaimGrounder::ground(&candidate, &evidence)`. If `report.grounded_ratio < 0.5`, reject the ungrounded synthesis and fall back to the deterministic extractive draft.

### Wave 10: Unified Episodic & Sensory Promotion Pipeline
- **Files:**
  - `crates/plugins/memory/phoenix-memory/src/core/service.rs`
  - `crates/plugins/memory/phoenix-memory/src/brain/sensory.rs`
- **Behavior:**
  - Add `MemoryService::promote_sensory_frame(frame_id, modality, summary, about, workspace)` and `MemoryService::record_milestone_episode(source_kind, source_ref, summary, about, workspace)`.
  - Both methods apply secret redaction (`redact_secrets`), byte-budget validation, and write `pillar = "experiential"`, `category = "episodic"` records to `MemorySubstrate` (with SQLite fallback when no substrate is attached).

### Wave 11: Closed-Loop Procedural Outcome & Failure-Lesson Linkage
- **Files:**
  - `crates/plugins/memory/phoenix-memory/src/core/service.rs`
  - `crates/hosts/phoenix-api/src/routes/cognitive/memory.rs`
- **Behavior:**
  - Add `MemoryService::record_procedural_outcome_with_lesson(record_id, succeeded, failure_context)` which calls `substrate.record_procedure_outcome(owner, record_id, succeeded)`.
  - When `succeeded == false`, it inspects the updated procedural record; if `failure_count >= 3` and the Laplace-smoothed confidence drops below `0.35`, it writes a linked `experiential` / `knowledge` failure-lesson record (`about = record.about`, `source_kind = "failure_recovery"`) and links it with a `contradicts` / `associated_with` edge so future recalls warn the agent.

### Wave 12: Swarm Corroboration Auto-Promotion & Blackboard Clear/Stream API
- **Files:**
  - `crates/hosts/phoenix-api/src/routes/cognitive/memory.rs`
- **Behavior:**
  - `POST /api/memory/substrate/{record_id}/corroborate` accepts optional `promotion_threshold` (default `3`), calls `substrate.corroborate(&owner, &record_id, by_agent)`, checks `substrate.promote_if_corroborated(&owner, &record_id, threshold)`, and returns `{ record_id, by_agent, corroboration_count, promoted }`.
  - `DELETE /api/memory/substrate/blackboard/{section}` clears active keys in `section` using tombstone posts via `Blackboard::clear_section` so audit history survives.
  - `GET /api/memory/substrate/blackboard/{section}/stream` streams current and updated section snapshots as Server-Sent Events (SSE).

### Wave 13: Frontend Memory Control Plane Parity (`apps/frontend`)
- **Files:**
  - `apps/frontend/src/lib/memory.ts`
  - `apps/frontend/src/components/sections/MemorySection.tsx`
- **Behavior:**
  - Add typed client wrappers in `apps/frontend/src/lib/memory.ts` for all `/api/memory/substrate/*` endpoints.
  - Extend the `"substrate"` tab in `MemorySection.tsx` with:
    - **Remember & Reconcile Card:** Create substrate records with pillar, category, about, and confidence, displaying the resulting reconciliation mode (`committed`, `skipped`, `superseded`, `uncertainty`).
    - **Per-Preset Hybrid Recall Card:** Run substrate recall across `Semantic`, `Episodic`, `Procedural`, `Preference`, `Prospective`, `Social`, `Spatial`, and `Temporal` presets.
    - **Record Actions in Inspector:** `Forget`, `Corroborate (+Auto-Promote)`, `Procedure Succeeded (+1)`, and `Procedure Failed (-1)`.
    - **Blackboard & Due Intentions / Parametric Panels:** Read/post/clear blackboard sections, view due prospective intentions, and list/register parametric adapters.

---

## 4. Verification Gates

1. `cargo check -p phoenix-storage-surrealdb -p phoenix-memory -p phoenix-api -p phoenix-cli` passes with 0 errors.
2. `cargo test -p phoenix-arch-tests` passes all unit tests and workspace gates (`G2`–`G6`).
3. `pnpm typecheck` (`tsc --noEmit`) in `apps/frontend` passes with 0 errors.
