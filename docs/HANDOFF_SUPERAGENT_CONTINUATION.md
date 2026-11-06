# MISSION: Continue the Phoenix Superagent implementation (Wave 3) — copy-paste this entire file into the next agent

## Repo & current state

- Repo: `C:\Users\PREM KUMAR\Videos\phoenix` (Windows, Git Bash shell)
- Branch: `feat/superagent-advanced-features` — do NOT switch branches, do NOT push
- Commit ladder (all work lives here):
  - `1150815` docs: V2 architecture + advanced-features plan
  - `a7661ef` R0: arch ratchet gates G2–G6 + dependency fixes
  - `53d8e40` Wave 1: durable spine + authorization core + Source SPI
  - `572b6ad` Wave 2: engine integration + 11 tools + GitHub WorkSource
- Tests are green: `cargo test -p phoenix-superagent` → **207 lib + 18 integration, 0 failures**; arch gates 5/5.
- Build (mandatory — shared cache): `export CARGO_TARGET_DIR='C:\Users\PREM KUMAR\Videos\phoenix\target'`

## Read first, in order

1. `AGENTS.md` (repo rules — obey strictly)
2. `docs/SUPERAGENT_ADVANCED_FEATURES_PLAN.md` — the feature spec (A1–A7, B1–B8, C1–C6, D1–D4, E1–E5, roadmap R0–R6)
3. `docs/EVERYTHING_PLUGIN_ARCHITECTURE_V2.md` — seams, provider roles, gates G1–G8
4. `docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` — V1 (process authority)

## DONE — do not redo

All inside `crates/plugins/proactive/phoenix-superagent/src/` unless noted:

- **R0** (`crates/kernel/phoenix-arch-tests/`): gates G2–G6 as ratchets with committed baselines. After adding new `.rs` files that match gate patterns, refresh via `cargo run -p phoenix-arch-tests --bin phoenix-arch-gates -- --update-baselines` and commit the baseline.
- **R1 durable spine**: `ids.rs` (blake-style content-hash keys), `effects.rs` (coalescing queue, at-most-once generation-guarded claims, backoff 2s→60s, `Later`, ordered kinds, health), `receipts.rs` (outbox: first-writer-wins, per-conversation ordering, withdrawal, provably-gone drops), `durable_store.rs` (ALL new SurrealQL lives here), `slots.rs` (`WorkerSlots` + human-priority +1 lane).
- **R2 auth core**: `gate.rs` (deterministic admission: allowed/bot lists, 3-cell admission table, follow-up override), `mandate.rs` (immutable Mandate + `Capabilities::clamp` — can only narrow), `policy.rs` (per-rule AcceptMode off/observe/auto, PolicyVersion hash, revalidation), `shadow.rs` (ShadowAudit + promotion readiness), `stage.rs` (ticket stages incl. `person/approval`).
- **R2/R3 engine integration**: `engine/intake.rs` (gate at front door, deterministic trigger ids, dedupe), `engine/eval.rs` (two-layer eval: explicit always; inferred per AcceptMode — off ignores w/o assessor calls, observe records would-accept, auto accepts with clamped capabilities), `engine/dispatch.rs` (SlotManager over WorkerSlots), `engine/coordinator.rs` (launch effects stored-first, receipted outbox for attention, `run_pass`, `resume_ticket` with revalidation), `config.rs` (`max_workers`, `eval_timeout_ms`, `policy_max_capabilities`).
- **R3**: `sources.rs` (WorkSource/WorkChannel SPI), `integrations/pull.rs` + `integrations/ci.rs`, `engine/github_source.rs` (GitHub WorkSource over injectable `GitHubTransport`), `tools/` (11 tools registered in `lib.rs`).

## CRITICAL SurrealDB 3.3.5 rules (learned by execution — violating them breaks tests)

1. `INSERT INTO table:`id` CONTENT {…}` is **invalid** → use `UPSERT table:`id` CONTENT {…}` (upsert) or `CREATE $id CONTENT $record` (param-bound).
2. JSON strings never coerce to `TYPE datetime` → all serde-fed datetime columns are `TYPE option<string>` holding RFC 3339 strings; a datetime coerces on CREATE but **not** on UPDATE of an existing row.
3. Explicit JSON `null` **fails** for `option<…>` columns → every Option field on record structs needs `#[serde(skip_serializing_if = "Option::is_none")]`.
4. Non-FLEXIBLE `object`/`array<object>` columns validate nested fields → free-form maps need `FLEXIBLE TYPE object` (incl. nested paths like `admission_matrix.table`).
5. Decode rows via the engine's `into_json_value()` — the tagged `serde_json::to_value` shape decodes into nothing; strip the `table:` record-id prefix and backtick/`⟨⟩` escaping (see `storage/repository.rs::parse_rows`).
6. Record ids render back as `` table:`key` `` (backticks for hyphen/colon keys).
7. `DEFAULT time::now()` is rejected on `option<string>` columns; writers send RFC 3339 strings computed in Rust.

## REMAINING WORK

### A. Batch 1 — three workstreams, disjoint files

**A1. Spine activation + governance** — files: `src/lib.rs`, `src/engine/coordinator.rs`, `src/api/routes.rs`, `src/storage/repository.rs`, `src/storage/schema.rs`
- Convert coordinator's `effects`/`outbox` Option fields to set-once interior mutability (`OnceLock` or `RwLock<Option<…>>`); keep the `with_*` builders compiling; add `pub fn attach_spine(&self, effects: Effects, outbox: Outbox)`. In `lib.rs activate()` call it after the spine schema application so the existing 2s `run_pass_cycle` drains the real queue. Test: attach → enqueue → pass claims/completes.
- Persist ShadowAudits (A5): `superagent_shadow_audit` table (deterministic id, rule_id, would_accept, evaluated_at string, decision_id; serde-default; CHANGEFEED per house style) + `save_shadow_audit` / `list_shadow_audits(after, limit)`; persist at the observe path in coordinator (log-and-continue on repo error).
- A7 approval endpoints in `api/routes.rs` (follow SuperagentPanelApi conventions): list tickets at stage `person/approval`; `POST /tickets/{id}/approval {approve, note?}` → approve: record an `ApprovalRecord` (serde-default Ticket field), clear `approval_pending`, deliver worker input, write `capability.granted` audit if reachable; deny: end ticket `stopped`. Plus `GET /shadow-audits` (paged) and `GET /promotion` (aggregate `RulePromotion` + `promotion_readiness` from persisted audits).

**A2. Capability enforcement** — files: NEW `src/enforce.rs`, `src/tools/*`
- `CapabilityGuard` over `mandate::Capabilities`: `check_path` (segment glob: `**`/`*`, write-vs-read specs), `check_net` (host + optional pinned port, deny-by-default), `check_shell` (allowlist ∩, blocklist ∪, empty allow ⇒ deny), `check_budget` (turns/wall/spend). `CapabilityViolation` enum → `impl From<…> for phoenix_core::PhoenixError` (follow `SlotUnavailable`'s pattern). ~15–20 unit tests.
- Wire into worker/router tools (path/command args, Mutating tools). Keep existing constructors compiling (add `with_capabilities` builders) and REPORT the exact new constructor expressions for `lib.rs`.

**A3. E2 retrospectives + E3 replay harness** — files: NEW `src/retrospective.rs`, NEW `src/replay.rs`, `src/storage/schema.rs` (additive), `src/storage/repository.rs` (additive)
- `superagent_retrospective` table (id, ticket_id, workspace/project "local", summaries, outcome, duration_ms, actors, at string; unique ticket index; CHANGEFEED).
- `RetrospectiveRecord` + pure `build_from_ticket` (from `domain::model` records) + `RetrospectiveStore` + `recall_context(records, max_chars)` — bounded "context, not authority" render.
- `ReplayHarness`: scripted `ReplayAssessor` implementing `engine::eval::Assessor`; `replay()` → `ReplayReport{gate_refusals, would_accept, agreement, disagreements}`; align with whatever disposition/decision storage exists — document gaps, never fabricate.
- REPORT the one call-site line for coordinator's ticket-end path; do NOT edit `engine/*`.

### B. Batch 2 — two workstreams, new files only

**B1.** NEW `src/engine/webhook_source.rs` (injectable `WebhookInbox` trait + HMAC-SHA256 verify via `sha2` — implement RFC 2104 HMAC manually if no `hmac` crate is in the workspace deps — + replay protection via timestamp window and seen-ids in the cursor), `src/engine/cron_source.rs` (5-field cron parser if no cron crate in workspace deps; next-run cursor; kind `"cron"`, `Trust::Machine`), `src/engine/fs_watch_source.rs` (injectable `FsSnapshotter` + snapshot diffing; no `notify` dependency).

**B2.** NEW `src/engine/gitlab_source.rs`, `src/engine/slack_source.rs` — same pattern as `engine/github_source.rs`: transport trait with REST-shaped JSON payloads, deterministic ids via `ids::key`, boundary-safe mention detection, bot/machine trust, JSON cursor contract, close-outcome mapping reusing `integrations/pull.rs` where shapes map, 15–20 tests each with fake transports.

### C. Integration (after batches)

Wire `engine/mod.rs` `pub mod …` lines; aggregate new `schema_statements()` applications in `lib.rs`; full test run; refresh G3 baseline if new files match patterns; commit per workstream.

### D. Deferred — do NOT start without operator

D3 multi-project columns (cross-cutting schema migration) · E1 per-ticket cost ledger (phoenix-models usage) · E4 decision-reuse ring + epistemic · E5 delegation ladder.

## HARD RULES

- Do not `git commit` unless the operator explicitly asks. When committing: stage only explicitly-listed files; NEVER `Cargo.lock`, never `crates/plugins/agents/phoenix-agent/*` or `hosts/*` (pre-existing user WIP — note `phoenix-agent/src/runs_surface.rs` already carries a one-line uncommitted import fix: `phoenix_plugin_sdk` → `phoenix_plugins`; leave it uncommitted).
- Prefer fixing code over weakening tests; every serde field `#[serde(default)]`; additive migrations only; SurrealQL only in `durable_store.rs` / `storage/schema.rs` / `storage/repository.rs`.
- Concurrency: run cargo commands with the shared `CARGO_TARGET_DIR`; keep single commands under 10 minutes.
- Verify: `cargo test -p phoenix-superagent` stays green; `cargo test -p phoenix-arch-tests --test gates` stays green.

## Report format

Per workstream: files changed; test counts before/after; final `cargo test` lines; anything deferred with the reason.
