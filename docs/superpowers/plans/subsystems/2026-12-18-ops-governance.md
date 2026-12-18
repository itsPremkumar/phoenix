# Operations & Governance Subsystem Plan

**Goal:** Port the thirteen Operations & governance workspace views of the old React app into the egui frontend - Effects, Execution modes, Files, Mods, Protocols, Validation (Reliability), Runtime config, Scheduled, Sentinel, Skills, Supervisor, Utilities and Integration - plus the shared MCP panel, without ever turning an unreported count, verdict, handoff or limit into `0`, an empty table or a success.

**Architecture:** Three layers and one shared panel. `ui-api::ops` owns the typed wire models and thin route clients over the Gateway (one submodule per old `lib/` domain); `ui-core::ops` owns the pure logic - honesty vocabulary, limit bounds, tone tables, query builders, form validation, per-read state machines and stale-read guards; `ui-sections::ops` owns only egui composition over `ui-design` primitives inside `ScreenContext`, with every string from `CopyCatalog` and every color/size from `TokenSet`. `ops/mcp_panel.rs` is a reusable panel owned here and mounted by the System page (Home & observability plan). Views hold no business state: `OpsState` lives in `AppState`, views emit `OpsAction`, and `AppHarness` drives them in tests.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_kittest 0.38 (tests only); serde + serde_json + toml; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`, `ui-app`. No new crate and no new workspace dependency.
**Spec:** Old reference (read-only): the thirteen files named in the inventory below plus `frontend/src/lib/{mcp,supervision,supervisor,moa,utilities,scheduled,skills,arena,side-effects,execution-modes-view,runtime-config,protocols,mods,sentinel,integration,files,reliability}.ts`; `frontend/src/lib/workspace-view.ts` for the routed ids. Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` (Global Constraints, File Structure, Soft-Coding Policy, Subsystem rollout row 12). Gap triage: `.superpowers/sdd/2026-12-18-rust-frontend-egui-rewrite/gap-triage.md` (Operations & governance rows).

## Global Constraints

- Soft coding only: no environment-specific value, color, size, radius, font, motion constant, user-visible string, route, endpoint, port, timeout, retry count, limit, diagnostic code, feature toggle or policy path appears as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`. Structural literals (Rust names, TOML keys, JSON field names, fixture names, test expectations) are allowed and documented where non-obvious.
- Rust toolchain 1.99.1 through `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: this plan stops at the verification step; the working tree stays uncommitted unless the operator authorizes commits.
- `frontend/` is read-only reference: no edits, moves, deletes or regeneration; `readonly-guard` compares against the task-start baseline and must report no new entries.
- No embedded database or SurrealDB storage features: every read and write goes through `ui-api`'s HTTP client to the external Phoenix gateway.
- Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

## Review Focus

1. **Unknown vs zero vs empty:** every count, rate, ceiling, hold expiry, fleet heartbeat, approval state and section version is `Option` on the wire; absent renders as "not reported", never `0`, "healthy", "none" or an empty success.
2. **Independent reads stay independent:** each view owns one read per resource (sentinel alone has six); one failed read degrades exactly its panel with the server's reason and never blanks the others.
3. **Mutation trust:** hold decisions, approvals, runtime-config saves, scheduled pause/resume/trigger, skill toggles, MCP toggles and sentinel acknowledge/resolve re-read after acting and render `applied: false`, 409 and 404 as facts beside the unchanged state.
4. **Secrets and redaction:** provider keys and MCP server commands are never echoed back, logged or stored in view state after submit; the receipt shows only `ref`/`status`.
5. **Stale and bounded reads:** a slow response for a view or filter the operator already left must not paint; audit (1000), holds (500), effects (500), sentinel analytics (200) and every ledger table stay inside configured caps and say when truncated.

## Old-Reference Inventory

| Old file | Lines | Behavior ported |
|---|---:|---|
| `sections/EffectsSection.tsx` | 677 | Effect journal: summary tiles, filtered journal, per-entry detail and reconcile console; verdict vocabulary comes from the server contract. |
| `sections/ExecutionModesSection.tsx` | 286 | Mode catalogue grouped by readiness (live / auto-routed / not-exposed); Arena ceilings and catalogue read; rows link to the owning view instead of inventing absent values. |
| `sections/FilesSection.tsx` | 259 | Per-thread upload list, upload, delete-with-confirm, artifact preview and download; disabled with a reason when no thread is active. |
| `sections/ModsSection.tsx` | 1,060 | Mod kernel: ordered chain, commands, impact preview, audit ledger and holds store with approve/reject reasons and expiry. |
| `sections/ProtocolsSection.tsx` | 1,197 | Five planes: A2A cards/delegation, agent-message roster/direct/broadcast/inbox, delivery ledger/blueprints/incidents, input polish and MoA status plus one real round. |
| `sections/ReliabilitySection.tsx` | 308 | Validation matrix: headline, workload rows with verdict/detail/run/thread/model/elapsed/error/checked-at, ledger tab, polling cadence, truncation notice. |
| `sections/RuntimeConfigSection.tsx` | 1,018 | Per-section config editors with versioned dirty-only saves, 409 conflict, provider-key add/list/delete, reload from disk, UiDefaults problems. |
| `sections/ScheduledSection.tsx` | 438 | Scheduled tasks list, create draft (cron/interval/timezone/agent), pause/resume/trigger/delete, run history and cron preview. |
| `sections/SentinelSection.tsx` | 838 | Sentinel plane: analytics health, kinds, handoff ledger with acknowledge/resolve notes, pass ledger, signal ledger, observe-only run. |
| `sections/SkillsSection.tsx` | 314 | Installed skill roster with enable toggles, missing-files flag, reload/install, and the proposals review queue. |
| `sections/SupervisorSection.tsx` | 508 | Autonomy status summary, latest pass, reports and signals ledgers, one real sentinel pass; honesty rules for absent counts. |
| `sections/UtilitiesSection.tsx` | 871 | Five tools: tool/toolset catalogue and visibility, pending approvals decide+resume, cross-session search, learning graph, interrupted-run recovery. |
| `sections/IntegrationSection.tsx` | 682 | Manifest coverage, autonomy loops and event bus, opt-in capabilities, plugin inventory with health, and the MCP server panel on System. |
| `lib/mods.ts`, `lib/side-effects.ts` | - | Null-preserving mappers, clamp windows (audit 100/1000, holds 100/500, effects 50/500), hold expiry/age views, path builders. |
| `lib/sentinel.ts`, `lib/supervisor.ts`, `lib/supervision.ts` | - | Sentinel analytics/kinds/escalations/reports/signals, autonomy status, fleet worker parsing (`_watching` reserved key), tone tables, bounded note. |
| `lib/runtime-config.ts`, `lib/protocols.ts`, `lib/moa.ts` | - | Section grouping and secret redaction, UiDefaults bounds (page size 1-500, refresh min 1000), A2A/roster/delivery/polish models, MoA evidence kinds. |
| `lib/utilities.ts`, `lib/scheduled.ts`, `lib/skills.ts`, `lib/mcp.ts`, `lib/integration.ts` | - | Tool/approval/search/learning/recovery models, schedule drafts and descriptions, skill/proposal models, MCP CRUD, coverage/autonomy/plugin models. |
| `lib/reliability.ts`, `lib/arena.ts`, `lib/execution-modes-view.ts` | - | Verdict tones and broken set, Arena ceilings/catalogue, `buildModeFamilies` readiness contract. |

## Typed API Models (`ui-api`)

Module `ui_api::ops` (one submodule per domain; every absent field is `Option`, never an invented default; `OpsError::{Configuration, Transport, Status, Decode, Read { route, reason }}` is the single error family).

| Domain | Models and fields |
|---|---|
| Effects | `SideEffectSummary { reported, scope, total, by_status, by_level, unknown, oldest_unknown_age_seconds, generated_at }`; `SideEffectEntry { tool_call_id, tool_name, status, level, thread_id, run_id, user_id, arguments_digest, result_digest, verdict, detail, owner_worker_id, lease_expires_at, attempt, created_at, updated_at, needs_reconciliation, reconcilable }`; `SideEffectList { reported, scope, status_filter, order, count, entries }`; `ReconcileResult { tool_call_id, verdict, status, reopened, escalated, reconcilable, entry }`; `SideEffectQuery { status, level, tool_name, run_id, thread_id, user_id, limit }` |
| Execution modes | `ModeReadiness { Live, AutoRouted, NotExposed }`; `ModeFact { label, value: Option<String> }`; `ModeFamily { id, name, blurb, readiness, readiness_note, view, action, facts }`; consumes shared `ArenaCeiling { enabled, default_agents, max_agents, default_wave, max_wave, estimate_tokens_per_call, confirmation_over_calls, max_calls_per_run, max_tokens_per_run, max_wall_seconds_per_run, max_judge_attempts, reasoning_bank_seed }`, `ArenaProfile { name, agents, wave, description }`, `ArenaModeInfo { mode, description, implemented }`, `ArenaCatalogue { profiles, modes }` |
| Files | `UploadedFile { name, size, mime_type }` (`mime_type` is the old `type`); `UploadLimits(serde_json::Value)` kept opaque; `UploadPreview { name, text }` |
| Mods | `ChainRow { order, mod, version, priority, first_party, subscribed_events }`; `ModDescription { name, version, description, priority, first_party, granted_capabilities, required_capabilities, subscribed_events, declared, observed, discrepancies, error }`; `ModFleet { total, chain, mods }`; `ModCommand { name, mod_name, description, requires_approval, registered_at }`; `ModCommandList { total, commands }`; `ModCommandResult { command, mod_name, status, output, requires_approval }`; `AuditEntry { timestamp, event, event_id, source, outcome, reason, duration_ms, chain, payload_digest, rewrites }`; `AuditStats { retained, capacity, events, by_mod, by_outcome }`; `AuditPage { total, entries, stats }`; `HoldRecord { hold_id, idempotency_key, tool_name, risk_level, reason, run_id, tool_call_id, created_at, decided_at, decided_by, decision, decision_reason, expires_at, impact }`; `HoldList { total, holds, store_file }`; `HoldDecisionResult { hold }`; `ImpactPreview { kind, measurable, summary, affected_paths, truncated, estimated_bytes, reason, evidence }`; `AuditQuery { limit, event_name, mod_name, outcome }`; `HoldQuery { decision, limit }` |
| Protocols | `A2ACapabilityCard { agent_id, name, description, version, skills, supported_protocols, input_schema, output_schema, auth_mode, availability, endpoint_url, created_at }`; `A2ADelegation { request_id, status, deliverable, evidence, error, execution_seconds, timestamp }`; `RosterAgent { name, role, status, extra: BTreeMap<String, Value> }`; `AgentSendResult { thread_id, status, extra }`; `DeliveryRecord { status, occurrence_id, channel, artifact_ref, error, extra }`; `InputPolishResult { rewritten_text, changed }`; MoA: `MoaStatus { capability_id, engine, engine_error, command, command_error, limits, limits_error, orchestrator, redaction, tool }`, `MoaCandidate { model_name, success, response, error, duration_ms }`, `MoaEvidenceKind { Real, Simulated, Failed, Other(String) }`, `MoaRunResult { prompt, consensus_response, candidates, candidate_models, total_duration_ms, evidence_kind, evidence_note }` |
| Reliability | `ReliabilityWorkload { key, title, kind, verdict, detail, run_id, thread_id, elapsed_seconds, model, server_error, checked_at }`; `ReliabilityMatrix { reported, reason, ledger_path, total, passed, broken, counts, returned, truncated, workloads, reason_text, runs, completed, failed, cancelled, success_rate, success_rate_reason }`; `VerdictTone { tone, label, broken }` |
| Runtime config | `RuntimeConfigEntry { section, reported, has_value, value, version, source, updated_at, applied, note }`; `RuntimeConfig { sections }`; `RuntimeSectionRow { id, label, entry }`; `UiDefaults { theme_id, locale, page_size, pagination, refresh }`; `UiPaginationDefaults { default_page_size, max_page_size }`; `UiRefreshDefaults { list_refresh_ms, poll_backoff_base_ms, poll_backoff_max_ms }`; `UiEffective<T> { value, source }`; `UiEffectiveDefaults { theme_id, locale, page_size, problems }`; `ProviderKeyRow { ref_id, status, added_at }`; `ProviderKeyReceipt { ref_id, status }`; `RuntimeConfigReload { applied, version, reason }`; `ConfigEditorParse { Parsed(Value), Invalid { line, message } }` |
| Scheduled | `ScheduledTask { id, title, prompt, schedule_type, schedule_spec, schedule_label, timezone, status, last_status, assistant_id, next_run }`; `TaskDraft { title, prompt, schedule_type, cron, interval_seconds, timezone, assistant_id }`; `ScheduleKind { Cron, Interval, Other(String) }`; `CronPreview { next_runs }` |
| Sentinel | `SentinelAnalytics { signals, by_kind, by_severity, escalations: SentinelEscalationCounts }`; `SentinelEscalationCounts { total, open, acknowledged, resolved }`; `SentinelKindEntry { kind, detail }`; `SentinelKinds { kinds }`; `SentinelEscalation { escalation_id, state, kind, subject, detail, signal_id, report_id, raised_at, created_at, updated_at }`; `SentinelEscalations { escalations, total, returned, truncated }`; `SentinelPassReport { id, state, created_at, finished_at, signals, escalations, by_kind, signal_ids, escalation_ids, checked }`; `SentinelReport { id, state, recorded_at, finished_at, signals, escalations, by_kind, signal_ids, escalation_ids, checked }`; `SentinelReports { reports, count }`; `SentinelSignal { id, state, kind, severity, subject, detail, report_id, at, recorded_at }`; `SentinelSignals { signals, count }`; `SentinelEscalationDecision { escalation, applied, note }`; `SentinelHealthView { tone, label_key, reason: HealthReason }`; `HealthReason { open, total, high, signals }` (tone words resolve to the shared `ui_design::Tone` at the view; never re-declared in `ui-api`) |
| Supervisor | `SupervisorStatus { sentinel, last_run: Option<SentinelLastRun>, signals_total, escalations_total, escalations_open }`; `SentinelLastRun { id, at, signals }`; `FleetWorker { worker_id, status, last_heartbeat_elapsed_seconds, progress_percent, current_action, active_task_id, unresolved_anomalies_count }`; `FleetSnapshot { workers, watching, observed_reason }` |
| Skills | `Skill { name, description, enabled, version, source, missing }`; `SkillProposal { id, name, description, status, reason }` |
| Utilities | `ToolSpec { name, description, risk, categories }`; `Toolset { name, description, enabled, tools }`; `Toolsets { known, active }`; `VisibleTools { visible, deferred, tool_search }`; `SearchHit { message_id, thread_id, role, content, created_at, score, truncated }`; `SearchSessionRow { thread_id, title, message_count, last_message_at, demoted }`; `SearchResults { hits, sessions, strategy, scanned }`; `LearningNode { id, label, kind, category, use_count, agent_created }`; `LearningEdge { from, to, relation, weight }`; `LearningGraph { nodes, edges, stats }`; `RecoveryRun { id, state, error, latest_event }`; `PendingApproval { id, run_id, thread_id, tool, call_id, argument_digest, risk, reason, state, decision_scope, created_at, expires_at, decided_at, actor }`; `ApprovalRevoked { id, revoked, reason }`; `ApprovalExpired { id, expired }` |
| Integration | `IntegrationHealth { manifest_found, manifest_version, coverage, coverage_reported, autonomy, event_bus, peer_network, capabilities, capabilities_reported, unwired, generated_at, plugins }`; `ClassCoverage { total, wired, intentionally_unwired, excluded }`; `CapabilityStatus { id, enabled, loadable, module, target, kind, description, error }`; `AutonomyStatus { reported, enabled, started_at, loops }`; `AutonomyLoopStatus { id, description, enabled, running, parked, park_reason, runs, failures, last_run_at, last_duration_seconds, last_error, last_summary, task_alive }`; `EventBusStatus { reported, enabled, published, dropped_total, subscribers }`; `PeerNetworkSummary { reported, enabled }`; `IntegrationPluginStatus { plugin, state, category, dependencies, capabilities, requested_permissions, granted_permissions, failure_reason }`; `PluginInventory { plugins, health_reported }`; `PluginInventoryItem { id, version, state, category, dependencies, capabilities, requested_permissions, granted_permissions, failure_reason, health }`; `PluginHealthStatus { healthy, message }` |
| MCP | `McpServer { name, enabled, command, description }`; `McpServerDraft { name, command, args }` |

## Module Layout

### `rust-frontend/crates/ui-core/src/ops/`

- `mod.rs` - re-exports only; `shared.rs` holds cross-view helpers (`tone_for_state`, `verbatim_or_unknown`, `bounded_note`, `table_summary`).
- `state.rs` - `OpsState` (one sub-state per view), `OpsAction`, `OpsReadKey`, and `ReadState<T>` consumed from `ui_core::read` (design-system owner), `PerReadErrors`, `Generation` guards, `apply_read`, `apply_action`.
- `honesty.rs` - `Reported<T> { Reported(T), NotReported }`, `presence`, `never_zero`, `not_reported_copy_key`.
- `limits.rs` - `bounded_limit`, `LimitError { BelowMin, AboveMax }`, `clamp_window`.
- `effects.rs`, `files.rs`, `mods.rs`, `protocols.rs`, `reliability.rs`, `runtime_config.rs`, `scheduled.rs`, `sentinel.rs`, `skills.rs`, `supervisor.rs`, `utilities.rs`, `integration.rs`, `mcp.rs`, `execution_modes.rs` - one pure module per view: mappers, tone tables, query builders, form validators, gating predicates and display helpers.

### `rust-frontend/crates/ui-sections/src/ops/`

- `mod.rs` - `ops_renderers() -> [(SectionId, SectionRenderer); 13]` registered through `SectionRegistry::register(id, renderer)` (no rail entry of its own beyond the configured navigation ids); `shell.rs` - `ops_page(ctx, OpsPageProps)` frame: header, tab row from config, per-read state boundary, error notice with the failed read's name, refresh control.
- `effects.rs`, `execution_modes.rs`, `files.rs`, `mods.rs`, `protocols.rs`, `reliability.rs`, `runtime_config.rs`, `scheduled.rs`, `sentinel.rs`, `skills.rs`, `supervisor.rs`, `utilities.rs`, `integration.rs` - one view file per tab owner, composing `ui-design` primitives and emitting `OpsAction`; `mcp_panel.rs` is the shared `mcp_panel(ctx, &mut McpState)` mounted by the System page.

## TDD Task List

Fixtures live under `rust-frontend/tests/fixtures/ops/`; snapshots under the configured `snapshot_dir`. Each task is red before it is green; test names are exact and asserted values are stated.
### Task 1: Shared ops state, honesty vocabulary and bounds
**Files:** Create `ui-core/src/ops/{mod,state,honesty,limits,shared}.rs`, `ui-core/tests/ops_state.rs`; Modify `ui-core/src/lib.rs`.
**Interfaces:** Produces `OpsState`, `OpsAction`, `OpsReadKey`, `PerReadErrors`, `Reported<T>`, `bounded_limit(limit: Option<u32>, default: u32, max: u32) -> Result<u32, LimitError>`; Consumes `ui_core::read::ReadState<T>` from the design-system owner.
**Tests:**
- `missing_number_is_not_reported_not_zero` - `Reported::from_option(None::<u32>) == NotReported`; `from_option(Some(0)) == Reported(0)`.
- `limit_above_max_is_refused_with_the_max` - `bounded_limit(Some(201), 50, 200)` -> `Err(LimitError::AboveMax { max: 200 })`.
- `limit_zero_is_refused` - `bounded_limit(Some(0), 50, 200)` -> `Err(LimitError::BelowMin { min: 1 })`.
- `absent_limit_uses_the_configured_default` - `bounded_limit(None, 50, 200)` -> `Ok(50)`.
- `one_failed_read_keeps_the_others` - mark `OpsReadKey::SentinelAnalytics` failed with `"timeout"` -> its error is `Some("timeout")` and `OpsReadKey::SentinelKinds` stays `None`.

### Task 2: Effects journal and reconciliation
**Files:** Create `ui-api/src/ops/effects.rs`, `ui-core/src/ops/effects.rs`, `ui-sections/src/ops/effects.rs`, `ui-api/tests/ops_effects.rs`, `ui-core/tests/ops_effects.rs`, `ui-sections/tests/ops_effects_view.rs`, fixtures `ops/side_effects_{summary,list}.json`.
**Interfaces:** `EffectsClient::{summary, list, entry, reconcile}`; `effect_query_path`, `reconcile_allowed`, `effect_tone`, `EffectsTab { Summary, Journal, Reconcile }`.
**Tests:**
- `unreported_summary_is_not_zero` - `reported: false, total: null` -> `total == NotReported`, tile shows the not-reported copy, never `0`.
- `unknown_entry_is_reconcilable_only_when_the_server_says_so` - `needs_reconciliation: true, reconcilable: null` -> `reconcile_allowed == false`.
- `journal_path_carries_every_filter` - status `unknown`, level `high_risk`, limit 50 -> `/side-effects?status=unknown&level=high_risk&limit=50`.
- `reconcile_result_reopened_is_shown` - `verdict: "undetermined", reopened: true` -> notice `ops.effects.reopened`.
- `ops_effects_three_tabs_render_in_config_order` - Summary, Journal, Reconcile.

### Task 3: Files
**Files:** Create `ui-api/src/ops/files.rs`, `ui-core/src/ops/files.rs`, `ui-sections/src/ops/files.rs`, tests `ui-api/tests/ops_files.rs`, `ui-core/tests/ops_files.rs`, `ui-sections/tests/ops_files_view.rs`, fixture `ops/uploads_list.json`.
**Interfaces:** `FilesClient::{list, upload, delete, limits, preview, artifact_url}`; `FilesProps { thread_id: Option<String> }`; `fmt_size -> Option<String>`, `encode_artifact_path`.
**Tests:**
- `upload_list_keeps_the_gateway_size_and_type` - first fixture row -> `name == "report.pdf"`, `size == 2048`, `mime_type == "application/pdf"`.
- `file_size_uses_kb_not_kib` - `fmt_size(2048) == Some("2.0 KB")`, `fmt_size(1_048_576) == Some("1.0 MB")`, `fmt_size(0) == None` (the view renders `ops.files.size_unknown`).
- `no_active_thread_disables_upload_with_a_reason` - `thread_id: None` -> upload disabled and reason `ops.files.no_thread`.
- `artifact_preview_path_encodes_each_segment` - `outputs/final report.pdf` -> `outputs/final%20report.pdf`.
- `delete_requires_confirmation` - pending delete `report.pdf` -> dialog names it; cancel keeps the row.

### Task 4: Mods kernel
**Files:** Create `ui-api/src/ops/mods.rs`, `ui-core/src/ops/mods.rs`, `ui-sections/src/ops/mods.rs`, tests `ui-api/tests/ops_mods.rs`, `ui-core/tests/ops_mods.rs`, `ui-sections/tests/ops_mods_view.rs`, fixtures `ops/mods_{fleet,audit,holds}.json`.
**Interfaces:** `ModsClient::{fleet, commands, run_command, audit, holds, decide_hold, preview_impact}`; `hold_expiry_view`, `hold_age`, `audit_path`, `holds_path`, `assert_hold_decision`, `ModsTab { Chain, Commands, Impact, Audit, Holds }`.
**Tests:**
- `audit_limit_defaults_to_100_and_caps_at_1000` - `None -> 100`, `Some(5000) -> 1000`.
- `holds_limit_defaults_to_100_and_caps_at_500` - `None -> 100`, `Some(501) -> 500`.
- `hold_without_expiry_is_gray_and_not_past` - `expires_at: None` -> `kind == NoExpiry`, `tone == Neutral`, `past == false`.
- `hold_with_passed_expiry_is_amber_and_past` - `expires_at: Some(1_000)`, now 2_000 -> `past == true`, `tone == Warn`.
- `unknown_hold_filter_names_the_allowed_set` - `"pendng"` -> `Err(HoldFilterError::Unknown { allowed: ["pending", "approved", "rejected", "expired"] })`.
- `manifest_disagreements_are_listed_one_per_row` - fixture mod with 2 discrepancies -> exactly 2 rows, never merged.
- `approval_command_is_confirmed_before_it_runs` - `requires_approval: true` -> Run disabled until the confirm control is on.
- `ops_mods_five_tabs_render_in_config_order` - Chain, Commands, Impact, Audit, Holds.

### Task 5: Protocols and MoA
**Files:** Create `ui-api/src/ops/{protocols,moa}.rs`, `ui-core/src/ops/protocols.rs`, `ui-sections/src/ops/protocols.rs`, tests `ui-api/tests/ops_protocols.rs`, `ui-core/tests/ops_protocols.rs`, `ui-sections/tests/ops_protocols_view.rs`, fixtures `ops/{a2a_cards,agent_roster,deliveries,moa_status,moa_run}.json`.
**Interfaces:** `ProtocolsClient::{a2a_cards, a2a_card, register_card, delegate, roster, register_agent, send_agent_message, inbox, task_deliveries, claim_delivery, mark_delivery, blueprints, launch_blueprint, incidents, resolve_incident, polish}`; `MoaClient::{status, run}`; `inbox_path`, `evidence_claim`, `ProtocolsTab { A2a, Messages, Deliveries, Polish, Moa }`.
**Tests:**
- `a2a_availability_is_verbatim` - `"busy"` -> badge `busy`, never "enabled".
- `inbox_read_does_not_mark_by_default` - `inbox_path("t-1", "scout", None)` ends `mark_as_read=false`.
- `delivery_without_status_is_unknown` - `status: null` -> `NotReported`, never `delivered`.
- `simulated_moa_round_is_not_model_output` - `evidence_kind: "simulated"` -> consensus inside a disclosure, banner `ops.protocols.moa_simulated`.
- `failed_moa_candidate_keeps_its_error` - `success: false, error: "timeout"` -> error text shown, response suppressed.
- `polish_unchanged_is_stated` - `changed: false` -> notice `ops.protocols.polish_unchanged`.
- `ops_protocols_five_tabs_render_in_config_order` - A2A, Agent messages, Deliveries, Input polish, MoA.

### Task 6: Validation matrix (Reliability)
**Files:** Create `ui-api/src/ops/reliability.rs`, `ui-core/src/ops/reliability.rs`, `ui-sections/src/ops/reliability.rs`, tests `ui-api/tests/ops_reliability.rs`, `ui-core/tests/ops_reliability.rs`, `ui-sections/tests/ops_reliability_view.rs`, fixture `ops/reliability_matrix.json`.
**Interfaces:** `ReliabilityClient::fetch`; `verdict_tone`, `matrix_headline`, `format_success_rate`, `broken_verdicts`, `ValidationTab { Overview, Workloads, Ledger }`.
**Tests:**
- `unreadable_ledger_is_not_an_empty_matrix` - `reported: false, reason: "ledger_not_found"` -> notice with the reason, no "0 workloads".
- `empty_ledger_has_no_success_rate` - `runs: Some(0)` -> `success_rate == None` and its reason is rendered.
- `unverified_counts_as_broken` - `"UNVERIFIED"` -> `tone == Danger`, `broken == true`.
- `pass_is_green` - `"PASS"` -> `tone == Ok`, `broken == false`.
- `truncated_ledger_says_so` - `truncated: true` -> notice `ops.reliability.truncated`.
- `ops_reliability_three_tabs_render_in_config_order` - Overview, Workloads, Ledger.

### Task 7: Runtime configuration and provider keys
**Files:** Create `ui-api/src/ops/runtime_config.rs`, `ui-core/src/ops/runtime_config.rs`, `ui-sections/src/ops/runtime_config.rs`, tests `ui-api/tests/ops_runtime_config.rs`, `ui-core/tests/ops_runtime_config.rs`, `ui-sections/tests/ops_runtime_config_view.rs`, fixtures `ops/{admin_config,provider_keys}.json`.
**Interfaces:** `RuntimeConfigClient::{fetch, save_section, list_keys, add_key, delete_key, reload}`; `redact_secrets`, `section_group`, `ui_defaults_problems`, `resolve_ui_defaults`, `parse_editor_text`, `RuntimeTab { Models, Workspace, Safety, Other, Keys }`.
**Tests:**
- `secret_values_render_redacted` - `api_key: "sk-live"` -> `[REDACTED]` and the raw value is absent from the view model.
- `unreported_section_has_no_editor` - `reported: false` -> save disabled, copy `ops.runtime_config.not_reported`.
- `stale_save_is_a_conflict_not_validation` - 409 with `version: 7` -> `Conflict { version: 7 }`.
- `page_size_above_max_is_a_problem` - 501 -> problem `field == "pageSize"`, message names 500.
- `provider_key_receipt_has_no_secret_field` - `ProviderKeyReceipt` exposes only `ref_id` and `status`.
- `editor_text_round_trips` - `{"a":1}` parses; `"{"` -> `Invalid { line }`.
- `ops_runtime_config_five_tabs_render_in_config_order` - Models & plugins, Workspace & UI, Security & limits, Other sections, Provider keys.

### Task 8: Scheduled tasks
**Files:** Create `ui-api/src/ops/scheduled.rs`, `ui-core/src/ops/scheduled.rs`, `ui-sections/src/ops/scheduled.rs`, tests `ui-api/tests/ops_scheduled.rs`, `ui-core/tests/ops_scheduled.rs`, `ui-sections/tests/ops_scheduled_view.rs`, fixture `ops/scheduled_tasks.json`.
**Interfaces:** `ScheduledClient::{list, create, pause, resume, trigger, delete, runs, preview_cron}`; `describe_schedule`, `validate_draft`, `ScheduledTab { Schedules, New, History }`.
**Tests:**
- `draft_without_title_is_refused` - `title: ""` -> `Err(DraftError::Missing { field: "title" })`.
- `cron_draft_requires_a_cron_expression` - `schedule_type: Cron, cron: None` -> error names `cron`.
- `interval_draft_requires_positive_seconds` - `0` -> error names `interval_seconds`.
- `schedule_label_prefers_the_servers_own_string` - `schedule_label: Some("daily 9am")` -> shown; absent -> composed from `schedule_spec`.
- `history_read_failure_is_an_error_not_an_empty_list` - failed runs read -> error notice, no empty table.
- `ops_scheduled_three_tabs_render_in_config_order` - Schedules, New schedule, Run history.

### Task 9: Sentinel plane
**Files:** Create `ui-api/src/ops/sentinel.rs`, `ui-core/src/ops/sentinel.rs`, `ui-sections/src/ops/sentinel.rs`, tests `ui-api/tests/ops_sentinel.rs`, `ui-core/tests/ops_sentinel.rs`, `ui-sections/tests/ops_sentinel_view.rs`, fixtures `ops/sentinel_{analytics,kinds,escalations,reports,signals}.json`.
**Interfaces:** `SentinelClient::{analytics, kinds, escalations, reports, run_pass, signals, acknowledge, resolve}`; `analytics_health_view`, `handoff_state_tone`, `severity_tone`, `bounded_note`, `SentinelTab { Overview, Kinds, Handoffs, Passes, Signals }`.
**Tests:**
- `open_handoff_outranks_high_severity` - open 1, total 3, high 2 -> `tone == Danger`, `label_key == "ops.sentinel.health.handoffs_waiting"`, `reason.open == 1`, `reason.total == 3`.
- `high_severity_without_handoff_is_amber` - open 0, high 2, signals 5 -> `tone == Warn`.
- `unknown_handoff_state_is_gray_never_green` - `state: None` -> `tone == Neutral`.
- `unrecognised_severity_is_gray` - `"urgent"` -> `tone == Neutral`.
- `resolution_note_is_bounded_at_2000` - 2,001 chars -> `Err(NoteTooLong { max: 2_000 })`.
- `one_failed_ledger_read_blanks_only_its_panel` - analytics fails, kinds answers -> kind rows render and exactly one notice names analytics.
- `ops_sentinel_five_tabs_render_in_config_order` - Overview, Kinds, Handoffs, Passes, Signals.

### Task 10: Skills library and proposals
**Files:** Create `ui-api/src/ops/skills.rs`, `ui-core/src/ops/skills.rs`, `ui-sections/src/ops/skills.rs`, tests `ui-api/tests/ops_skills.rs`, `ui-core/tests/ops_skills.rs`, `ui-sections/tests/ops_skills_view.rs`, fixtures `ops/{skills,skill_proposals}.json`.
**Interfaces:** `SkillsClient::{list, set_enabled, reload, install, proposals, approve, reject}`; `is_missing`, `proposal_status_tone`, `SkillsTab { Library, Proposals }`.
**Tests:**
- `missing_files_are_flagged` - `missing: true` -> badge `ops.skills.missing`.
- `disabled_skill_renders_toggle_off` - `enabled: false` -> toggle off.
- `proposal_status_is_verbatim_and_unknown_is_gray` - `"pending"` -> badge `pending`; `"weird"` -> `tone == Neutral`.
- `reload_result_is_shown_verbatim` - `"reloaded 4"` -> notice text unchanged.
- `ops_skills_two_tabs_render_in_config_order` - Skill library, Proposals.

### Task 11: Supervisor, autonomy status and fleet
**Files:** Create `ui-api/src/ops/{supervisor,supervision}.rs`, `ui-core/src/ops/supervisor.rs`, `ui-sections/src/ops/supervisor.rs`, tests `ui-api/tests/ops_supervisor.rs`, `ui-core/tests/ops_supervisor.rs`, `ui-sections/tests/ops_supervisor_view.rs`, fixtures `ops/{autonomy_status,supervision_fleet}.json`.
**Interfaces:** `SupervisorClient::{status, reports, run_pass, signals}`; `SupervisionClient::{fleet, anomalies, recover, adopt}`; `parse_fleet_workers`, `watchdog_detail`, `observed_reason`, `SupervisorTab { Loops, Sentinel, History, Signals }`.
**Tests:**
- `a_count_the_server_omitted_is_not_zero` - `signals_total: null` -> `NotReported`.
- `no_recorded_pass_is_not_a_zero_signal_run` - `last_run: null` -> `ops.supervisor.no_pass`.
- `worker_without_heartbeat_is_not_zero_seconds` - `last_heartbeat_elapsed_seconds: null` -> `NotReported`.
- `reserved_fleet_keys_are_not_workers` - map `{ "w1": {...}, "w2": {...}, "_watching": true }` -> `workers.len() == 2`, `is_watching == Some(true)`.
- `recover_needs_a_worker_id` - `""` -> `Err(RecoverError::MissingWorker)`.
- `ops_supervisor_four_tabs_render_in_config_order` - Loops, Sentinel, History, Signals.

### Task 12: Utilities - tools, approvals, search, learning, recovery
**Files:** Create `ui-api/src/ops/utilities.rs`, `ui-core/src/ops/utilities.rs`, `ui-sections/src/ops/utilities.rs`, tests `ui-api/tests/ops_utilities.rs`, `ui-core/tests/ops_utilities.rs`, `ui-sections/tests/ops_utilities_view.rs`, fixtures `ops/{tools,toolsets,visible_tools,session_search,learning_graph,recovery_runs,approvals}.json`.
**Interfaces:** `UtilitiesClient::{tools, toolsets, visible_tools, search, learning_graph, recovery_runs, resume_run, approvals, approval_review, decide, resume, revoke, expire}`; `can_decide_approval`, `can_resume_approval`, `UtilitiesTab { Tools, Approvals, Search, Learning, Recovery }`.
**Tests:**
- `approval_decision_requires_a_decidable_state` - `"pending"` -> true; `"expired"` -> false.
- `resume_requires_a_decided_approval` - `"approved"` -> true; `"pending"` -> false.
- `revoke_trims_and_keeps_the_reason` - `"  duplicate  "` -> `ApprovalRevoked { reason: "duplicate", revoked: true }`.
- `truncated_search_hit_is_marked` - `truncated: true` -> marker rendered.
- `recovery_run_without_event_has_no_latest_line` - `latest_event: null` -> `NotReported`.
- `visible_tools_keeps_deferred_separate` - visible 3, deferred 2 -> counts 3/2, `tool_search` named.
- `ops_utilities_five_tabs_render_in_config_order` - Tools, Approvals, Search, Learning, Recovery.

### Task 13: Integration health, plugins and the MCP panel
**Files:** Create `ui-api/src/ops/{integration,mcp}.rs`, `ui-core/src/ops/{integration,mcp}.rs`, `ui-sections/src/ops/{integration,mcp_panel}.rs`, tests `ui-api/tests/ops_integration.rs`, `ui-core/tests/ops_integration.rs`, `ui-sections/tests/ops_integration_view.rs`, fixtures `ops/{integration_health,plugin_inventory,mcp_config}.json`.
**Interfaces:** `IntegrationClient::{health, plugins}`; `McpClient::{config, set_enabled, add, delete, reset_cache}`; `coverage_totals`, `mcp_server_form`, `IntegrationTab { Coverage, Runtime, Capabilities, Plugins }`.
**Tests:**
- `an_unreported_manifest_is_unknown_not_absent` - `manifest_found: null` -> `NotReported`; `false` -> `Absent`.
- `unreported_coverage_is_not_zero_coverage` - `coverage_reported: false` -> `NotReported`.
- `parked_loop_keeps_its_reason` - `parked: true, park_reason: "quota"` -> reason shown.
- `plugin_without_health_is_not_healthy` - `health: null` -> `NotReported`, never green.
- `mcp_server_without_command_is_refused` - `command: ""` -> `Err(FormError::Missing { field: "command" })`.
- `ops_integration_four_tabs_render_in_config_order` - Manifest coverage, Autonomy & event bus, Opt-in capabilities, Plugins.

### Task 14: Execution modes catalogue
**Files:** Create `ui-api/src/ops/arena.rs`, `ui-core/src/ops/execution_modes.rs`, `ui-sections/src/ops/execution_modes.rs`, tests `ui-api/tests/ops_arena.rs`, `ui-core/tests/ops_execution_modes.rs`, `ui-sections/tests/ops_execution_modes_view.rs`, fixtures `ops/arena_{config,catalogue}.json`.
**Interfaces:** `ArenaClient::{config, catalogue}`; `build_mode_families`, `live_family_count`, `summary_sentence`, `ModeReadiness`.
**Tests:**
- `a_failed_arena_read_is_named_on_its_family` - config and catalogue both fail -> Arena family readiness `NotExposed`, note contains the error text.
- `an_advertised_but_unimplemented_mode_is_not_snapped` - mode `plan`, `implemented: false` -> fact value `not implemented`.
- `a_ceiling_the_server_omitted_is_null` - `max_agents: null` -> fact value `NotReported`.
- `families_are_counted_per_readiness` - live 1, auto-routed 2, not-exposed 3 -> tab counts 1/2/3.
- `summary_counts_only_live_families` - live 1 -> sentence contains `1`.
- `three_readiness_tabs_render_in_config_order` - Measured, Auto-routed, No read route.

### Task 15: Ops shell, navigation, copy coverage and verification stories
**Files:** Create `ui-sections/src/ops/{mod,shell}.rs`, `ui-sections/tests/ops_shell.rs`, `ui-verify/tests/ops_stories.rs`, `rust-frontend/tests/scripts/ops_{mods_hold,effects_reconcile,sentinel_handoff}.json`; Modify `rust-frontend/config/ui.toml`, `rust-frontend/config/copy.toml`, `ui-core/src/state.rs` (`AppState.ops`), `ui-sections/src/lib.rs`.
**Interfaces:** `ops_renderers()`, `OpsPageProps { view: SectionId, tab: Option<String> }`, `ops_page`; Consumes `ScreenContext<'_>`, `TokenSet`, `CopyCatalog`, `OpsState`.
**Tests:**
- `every_ops_navigation_entry_resolves` - all 13 configured ids resolve in the registry.
- `ops_registry_matches_configured_navigation` - set equality, 13 entries, no duplicates.
- `every_ops_view_renders_under_the_shipped_config` - `AppHarness` over all 13 views -> zero diagnostics.
- `unknown_tab_id_falls_back_to_the_first` - `"nope"` -> first configured tab.
- `every_referenced_copy_key_exists` - no `CopyError::Missing`.
- `ops_snapshot_matrix_is_complete` - 192 expected snapshot names present and reviewed.

## Snapshot Matrix

| Axis | Values | Count |
|---|---|---:|
| Theme | `phoenix-dark`, `phoenix-light` | 2 |
| Scale | 1.0, 1.5, 2.0 | 3 |
| Viewport | 1440x900, 1024x720 | 2 |
| Base views (default tab) | 13 views x 12 combinations | 156 |
| Critical tabs | Mods/Holds, Runtime config/Provider keys, Sentinel/Handoffs | 36 |
| **Total** | | **192** |

Naming: the shared `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`; here `<subsystem>` is `ops` and `<state>` is `{view}_{tab}` (e.g. `ops/phoenix-dark_1.5_1024x720_mods_holds.png`), replacing `{view}_{tab}_{theme}_s{scale}_{width}x{height}`. Every snapshot runs with the shipped config; `threshold = 0.6` and `max_failed_pixels = 0` come from `[verification]`, and a snapshot is accepted only when `--diagnose` is clean for the same frame. No snapshot is regenerated to mask a layout change.

## Acceptance Criteria

- `cargo test --workspace` (in `rust-frontend/`, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) green with asserted counts, not a filter that matches nothing.
- `cargo clippy --workspace --all-targets -j 1 -- -D warnings` and `cargo fmt --all --check` exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` reports zero diagnostics for all 13 ops views and every configured tab.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports zero findings; the allowlist is unchanged.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No `unsafe`, `#[allow]`, `unwrap`/`expect`/`panic!` introduced; the repository ratchet counts did not increase.
- Every Gateway failure renders a typed error naming the read; no default, silent empty-success or swallowed error path exists in `ui-core::ops`.
- All 13 navigation entries resolve, every referenced copy key exists, all 192 snapshots are reviewed; no commits: work stops after verification.

## Soft-Coding Table

| Category | Owner file | Ops values |
|---|---|---|
| Navigation and view list | `config/ui.toml [navigation]` | 13 ops entries, ids matching the registry |
| Tab ids and order | `config/ui.toml [sections.ops.<view>]` | one ordered tab list per view (e.g. Mods: chain, commands, impact, audit, holds) |
| Runtime limits | `config/ui.toml [limits.ops]` | audit 100/1000, holds 100/500, effects 50/500, sentinel analytics 50/200, resolution note 2000, page size 1-500 |
| Refresh cadence | `config/ui.toml [sections.ops]` | `poll_ms` per view (Validation keeps the old 10-second cadence) |
| User-visible text | `config/copy.toml` | every `ops.*` label, reason, empty state and notice |
| Design values | `config/themes/*.toml` | colors, spacing, type and motion through `TokenSet`; semantic tones resolve to token names |
| Gateway routes | `ui-api::ops::routes` | path constants (protocol constants), documented per route |
| Diagnostic codes and paths | `config/ui.toml [verification]`, `[readonly]` | the shared code list (ops adds none), `frontend/`, fixture and snapshot directories |

## Foundation Integration Points

- `UiConfig` - gains `[sections.ops]`, `[limits.ops]` and the 13 navigation entries; `validate` rejects a tab id outside its view's list, duplicate navigation ids, non-positive limits and a missing ops copy key.
- `TokenSet` - the only source of ops colors, spacing, type and motion; tone names map through tokens, never to `Color32` literals.
- `CopyCatalog` - all `ops.*` keys; a startup check walks the key set referenced by `ops_renderers` and fails on the first missing key.
- `ScreenContext` - every entry point is `fn ops_view(ctx: &mut ScreenContext<'_>)`; `OpsState` lives at `ctx.state.ops`, limits at `ctx.limits.ops`, no second context type or global state.
- `AppHarness` - the kittest wrapper `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) built from the shipped config; ops interaction, diagnostic and snapshot tests use it (plus `egui_kittest` queries) with the scripted routes above, never a bespoke driver; raw `egui_kittest::Harness` keeps its own name.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; the ops views register their configured ids.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
