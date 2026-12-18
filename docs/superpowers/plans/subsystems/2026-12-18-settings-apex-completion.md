# Settings, Apex, Completion and Proactive subsystem plan

**Subsystem:** Settings, Apex, Completion and Proactive - the operator's configuration surface, the APEX executive control plane, the acceptance-contract ledger and the proactive agenda.
**Plan id:** `2026-12-18-settings-apex-completion`
**Foundation plan:** [2026-12-18-rust-frontend-egui-rewrite](../2026-12-18-rust-frontend-egui-rewrite.md)
**Old reference:** `frontend/` (React 19 + Tauri), strictly read-only.

**Goal:** Port the four sections into `rust-frontend/` as egui 0.38 views over pure, tested `ui-core` logic and typed `ui-api` models, preserving every honesty rule of the old UI: absent is never zero, a failed read is never an empty success, a click never paints state the server did not confirm, and a successful run is never called verified.

**Architecture:** `ui-api` owns the wire models and endpoint paths; `ui-core::{settings,apex,completion,proactive}` owns the pure mappers, tri-state resource states, filter/bounds validation and decision tables; `ui-sections::{settings,apex,completion,proactive}` owns only egui composition over `ui-design` primitives. Views hold no business state: per-section state lives in `AppState`, reaches views through `ScreenContext`, and views emit typed actions. No view calls reqwest.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_extras 0.38; egui_kittest 0.38 (tests only); serde + toml; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`; reqwest + tokio reached only through `ui-api`.

**Spec:** Old reference `frontend/src/components/sections/{SettingsSection,ApexSection,CompletionSection,ProactiveSection}.tsx`; `frontend/src/lib/{apex,completion,proactive,preferences,operator,theme,assist,reasoning-effort,system,integration,model-capabilities,multimodal}.ts`; `frontend/src/components/{ApexModePicker.tsx,patterns/SettingsCard.tsx}`; foundation plan Global Constraints, File Structure, Soft-Coding Policy and the Subsystem rollout table (row 9, "form validation, persistence, honesty on missing values").

## Global Constraints

- **Soft coding only:** no color, size, radius, font, motion constant, user-visible string, route, endpoint, timeout, retry count, limit, diagnostic code or feature toggle appears as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`.
- Rust 1.99.1 via `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: stop after the verification step; committing requires separate operator authorization.
- `frontend/` is read-only: no edits, moves, deletes or regeneration.
- No embedded database and no SurrealDB storage features: these views talk to the existing Phoenix gateway over HTTP through `ui-api` only.

## Review Focus

1. **Absent vs zero** - every count, quota, timestamp, gate count and acceptance flag is `Option` on the wire; `null`/absent must render as "not reported"/"unreported", never `0`, `false`, "passed" or an empty list.
2. **Unconfirmed state is never painted** - theme, density, model, operator name and the APEX switch render only server-confirmed values; a pending or refused write leaves the previous state with the server's reason beside it.
3. **Independent reads stay independent** - one rejected read (models, providers, probes, agenda, signals, session, approvals, posture, detail) must not blank the panels that answered; each resource keeps its own state.
4. **Mutation trust** - approve/reject, pause/resume/stop, finalize, plan approve/activate and provider-key writes re-read after acting; `applied: false`, `enforced: false`, `durable: false`, truncated lists and 403/409 refusals are rendered as facts, not inferred success.
5. **Bounds and provenance** - session history, approvals, candidates, scopes, events and probes are bounded by config; tab lists, filter vocabularies, page sizes, presets, limits and every string come from config/copy/theme, and locale formatting never invents a value.

## Old-reference inventory

- `frontend/src/components/sections/SettingsSection.tsx` - six-domain settings page: gateway badge, tri-state preference reads (`ui.theme`, `ui.density`, `composer.model`), operator name draft/save/clear, workspace profile and update state, feature-flag cards, theme cards, density, server-backed suggestions, model studio with search/filters/capability badges/effort ladder, provider keys with show/hide, custom endpoint presets, subsystem probes, API routing overview, integration coverage, cache actions, voice and speakers report, update confirm dialog.
- `frontend/src/components/sections/ApexSection.tsx` - six-tab APEX control plane: server-confirmed autopilot switch with profile picker, control-plane/fleet facts, objective create-and-dispatch form with mission ceilings, session control (pause/resume/stop, steer, replan, acceptance evidence form, approval gate, run diagnostic, resource use), bounded session history, contract preview and policy sites, health/invariants/session-drift notices, cycle and sweep verbs with their no-work disclosures.
- `frontend/src/components/sections/CompletionSection.tsx` - four-tab acceptance-contract ledger: engine posture and check allowlist, filtered scope list with null-preserving counts, scope detail (contract, task DAG, gates, reviewer attribution, lifecycle verbs, reconciliation audit, finalization preview and guard), routes/durability note.
- `frontend/src/components/sections/ProactiveSection.tsx` - five-tab proactive agenda: engine and superagent controls, kill switch, attention state, emitted signals, metrics, candidate cards with feedback/decision/promote/plan-review/approve/activate, signal inbox and retries, notification policy and receipts, proposal form with JSON evidence.
- `frontend/src/lib/apex.ts` - null-preserving mappers, `ApexBlock` split, `ENABLE_PROFILES` (off excluded), `profileToAdopt`, rung hints, chip view, `liveRung`, quota/budget mapping, session record/usage/acceptance, control verbs, approvals, goals, mode enable/disable.
- `frontend/src/lib/completion.ts` - server vocabularies, `clampScopeLimit`/`clampEventLimit`, null-preserving health/checks/scopes/detail/events/report mappers, refusal parsing, filter/mode/verdict validation, `gatesPassedText`, `freshnessText`.
- `frontend/src/lib/proactive.ts` - candidate/signal/goal/outcome/metrics/preferences/receipt/engine/superagent models and routes; config round-trip keeps the raw object; attention and signal-kind recognition.
- `frontend/src/lib/preferences.ts` - tri-state server preference read/write, stored-envelope and wrapped-payload unwrapping, rollback callback on write failure.
- `frontend/src/lib/operator.ts` - operator identity, initials, whitespace-collapsing 64-char name normalization, anonymous defaults, hydration cache and change notification.
- `frontend/src/lib/theme.ts` - `ThemeMode` vocabulary, system resolution against OS preference, density mode.
- `frontend/src/lib/reasoning-effort.ts` - canonical ladder and labels, aliases, per-model ladder, clamp to strongest declared rung, option rows, unavailable reason.
- `frontend/src/lib/assist.ts` - tri-state follow-up suggestions read from `/suggestions/config`.
- `frontend/src/lib/system.ts` - `Probe { key, label, blurb, ok: boolean | null, detail, ms }` and the probe aggregation rules.
- `frontend/src/lib/integration.ts` - `IntegrationHealth` coverage classes and `coverage_reported`.
- `frontend/src/lib/model-capabilities.ts` - tri-state capability badges for model cards.
- `frontend/src/lib/multimodal.ts` - capabilities report: voice enabled, wake word engine/threshold/armed, engine rows by capability and tier, note.
- `frontend/src/components/ApexModePicker.tsx` - rung picker semantics (off excluded, disclosure sentence).
- `frontend/src/components/patterns/SettingsCard.tsx` - card/row/header layout reused by all four sections.
- `frontend/src/lib/http.ts` - `failureText`, `clampLimit`, reason bounds (shared behavior mirrored, not copied).

## Typed API models (`ui-api`)

Extend `ui_api::models` at its owner; field names are the Rust names. Reuse `ChatModel` from the chat subsystem plan instead of a second model catalog type.

**Settings**

| Model | Fields |
|---|---|
| `SubsystemProbe` | `key`, `label`, `blurb`, `ok: Option<bool>`, `detail`, `ms: u64` |
| `FeatureFlags` | `agents_api`, `browser_control`, `web_search`, `web_read`, `mcp_tasks`, `subagent_batches` - each `Option<bool>` |
| `ProviderCatalogItem` / `ProviderModelRef` | provider `id`, `name`, `category`, `configured: bool`, `masked_key: Option<String>`, `key_env: Option<String>`, `portal_url: Option<String>`, `free_tier_note: Option<String>`, `default_models: Vec<ProviderModelRef>`; ref `id`, `name` |
| `IntegrationHealth` / `CoverageClass` | health `coverage: BTreeMap<String, CoverageClass>`, `coverage_reported: bool`; class `wired: u32`, `total: u32` |
| `CapabilitiesReport` / `VoiceCapability` / `WakeWord` / `VoiceEngineRow` | report `voice`, `rows`, `note`; voice `enabled: bool`, `wake_word: Option<WakeWord>`; wake `engine: Option<String>`, `threshold: Option<f64>`, `armed_default: Option<bool>`; row `capability`, `tier`, `engine`, `status`, `detail` |
| `PreferenceEnvelope` | `owner_id`, `namespace`, `payload: serde_json::Value` |
| `UpdateIdentity` / `UpdateState` | identity `repository_url`, `repository_branch`, `release_channel`, `agent_id`, `alpha_version`, `git_commit`, `update_state` - each `Option<String>`; update `state`, `can_apply: Option<bool>`, `reason`, `available_version`, `latest_tag` |

`UpdateState` is the one shared update-state enum in `ui-api` (Settings owns it; the Workflows plan consumes it). `CapabilitiesReport`, `VoiceCapability`, `WakeWord`, `VoiceEngineRow` and `PreferenceEnvelope` are owned here; the Misc plan consumes them and defines no second copy.

**Apex**

| Model | Fields |
|---|---|
| `ApexBlock<T>` | enum `Available(T)` / `Unavailable { reason }` |
| `Quota` | enum `Value(u64)`, `Unlimited` (wire `null`), `Unknown` (field absent) |
| `ApexProfile` | `Off`, `Assist`, `Autonomous`, `ApexMax`; an unknown wire word stays a `String` |
| `ApexBudget` | `max_active_agents`, `max_parallel_tasks`, `max_delegation_depth`, `max_replans`, `max_retries_per_failure_class`, `max_runtime_minutes`, `max_tool_calls`, `max_total_tokens` - all `Quota` |
| `ApexContract` | `profile`, `enabled`, `digest`, `budget`, `emergency_stop`, `authority_granted: Vec<String>`, `protected_actions: BTreeMap<String, String>`, `policy_sites: Vec<ApexPolicySite>`, `policy_sites_live`, `policy_sites_missing`, `note` |
| `ApexFleet` / `ApexSessions` | fleet `mode`, `generation: Option<u64>`, `reason`, `estop_sentinel`, `admits_work`; sessions `total`, `by_state`, `by_dispatch_state`, `by_run_status`, `needs_attention`, `active`, `terminal` (counts `Option<u64>`, breakdowns `Option<BTreeMap<String, Option<u64>>>`) |
| `ApexInvariant` / `ApexInvariantReport` | invariant `id`, `statement`, `live`, `module`, `symbol`, `reason`, `probe_scope`, `runtime_enforcement_verified`; report `declared`, `live`, `all_live`, `probe_scope`, `runtime_enforcement_verified`, `invariants` |
| `ApexStatus` | `schema`, `contract: ApexBlock<ApexContract>`, `fleet`, `sessions`, `invariants: Option<ApexInvariantReport>`, `session: Option<ApexBlock<ApexSessionSummary>>` |
| `ApexMode` | `enabled`, `contract_enabled`, `profile: String`, `scope_key`, `changed`, `contract_digest`, `durable: Option<bool>`, `reason`, `enabled_at`, `updated_at`, `load_note`, `load_error`, `active_session: Option<ApexSessionRecord>` |
| `ApexSessionRecord` / `ApexUsage` / `ApexAcceptanceSummary` | record `session_id`, `owner`, `objective`, `state`, `profile`, `contract_digest`, `dispatch_state`, `run_id`, `run_status`, `mission_id`, `thread_id`, `blocked_reason`, `cycle_count`, `replan_limit`, `token_limit`, `tool_call_limit`, `runtime_limit_minutes`, `usage`, `acceptance_criteria`, `acceptance`, `created_at`, `updated_at`; usage six `Option<u64>`; acceptance `report_id`, `passed`, `all_evaluated`, `all_hold`, `evaluator`, `generated_at`, `criteria` |
| `ApexApprovals` / `ApexApprovalRecord` / `ApexApprovalDecision` | approvals `available`, `reason`, `count`, `pending`, `returned`, `truncated`, `approvals`; record `approval_id`, `session_id`, `status`, `note`, `requester`, `operator`, `action: Option<BTreeMap<String, String>>`, `requested_at`, `decided_at`; decision `approval`, `resumed`, `session: Option<ApexSessionRecord>` |
| `ApexControlAction` / `ApexControlOutcome` / `ApexDispatchResult` | action `Pause`, `Resume`, `Stop`; outcome `applied`, `reason`, `session`, `note`; dispatch six `Option<u64>` counts plus `errors: Vec<ApexDispatchError>` |
| `ApexCycleResult` / `ApexDecision` / `ApexCycleStep` / `ApexSweepResult` | cycle `session_id`, `decision`, `steps`, `state_before`, `state_after`, `changed`; decision `action`, `reason`, `confidence`, `blocked`; step `name`, `outcome`, `detail`; sweep `session_id`, `decision`, `state_after`, `changed` |
| `ApexChipView` / `ApexChipTone` | tone `Loading`, `Unknown`, `Off`, `On`, `Degraded`; `state`, `profile`, `title` |

**Completion**

| Model | Fields |
|---|---|
| `CompletionHealth` / `CompletionLimits` / `CompletionChecks` | health `readable`, `error`, `path`, `count`, `events`, `enabled`, `mode`, `enforcing`, `guarding`, `policy_id`, `workspace_root`, `checks: Option<Vec<String>>`, `limits`, `generated_at`; limits seven `Option<u64>`; checks `checks`, `reverify_modes`, `scope_statuses`, `task_states`, `gate_statuses`, `event_kinds`, `policy`, `limits` (lists `Option<Vec<String>>`) |
| `ScopeSummary` / `ScopeList` | summary `scope_id`, `owner_id`, `thread_id`, `mode`, `status`, `status_reason`, `request_snapshot`, `request_revision`, `contract_valid`, `contract_digest`, `requirements_total/met`, `tasks_total/verified/in_flight`, `gates_total/required/passed/stale`, `evidence_total`, `dispatches_total`, `finalize_attempts`, `no_progress_count`, `budget_exhausted`, `created_at`, `updated_at`, `finished_at`, `final_status` (counts/flags `Option`); list `reported`, `scope`, `count`, `scopes: Option<Vec<ScopeSummary>>` |
| `ContractView` / `RequirementRow` / `ContractFinding` | contract `contract_id`, `version`, `digest`, `valid`, `findings: Option<Vec<ContractFinding>>`, `requirements: Option<Vec<RequirementRow>>`; requirement `requirement_id`, `intent`, `mandatory`, `observable`, `task_id`, `gate_ids`, `status`, `evidence_ids`, `request_revision`, `notes`; finding `code`, `severity`, `message`, `subject_id` |
| `TaskView` / `GateView` / `EvidenceRow` | task `task_id`, `title`, `objective`, `parent_id`, `depends_on`, `gate_ids`, `state`, `owner`, `owns`, `expected_outputs`, `integration`, `dispatch_ids`, `blocked_reason`, `attempts`, `max_attempts`, `depth`, `children`, `gate_statuses`, `dispatchable`, `readiness_reason`, `blocking`; gate `gate_id`, `task_id`, `title`, `required`, `kind`, `check_ref`, `expectation: serde_json::Value`, `status`, `evidence_ids`, `risk_tier`, `approval_policy`, `definition_digest`, `attempts`, `last_failure`, `waiver_reason`, `latest_evidence`, `approval_live`; evidence `evidence_id`, `gate_id`, `task_id`, `check_ref`, `check_version`, `outcome`, `reason`, `summary`, `exit_code`, `output_preview`, `output_truncated`, `freshness`, `invalidation_reason`, `duration_seconds`, `worker`, `ended_at` |
| `DispatchView` / `OwnershipView` / `BudgetView` | dispatch `dispatch_id`, `wave_id`, `task_id`, `agent`, `attempt`, `state`, `handle`, `requested_at`, `started_at`, `finished_at`, `launch_error`, `terminal_reason`, `verified`; ownership `task_id`, `owner`, `paths`, `claimed_at`, `expires_at`; budget `max_tasks`, `max_depth`, `max_concurrency`, `max_gate_runs`, `wall_clock_seconds`, `gate_runs_used`, `exhausted`, `exhaustion_reason` |
| `Blocker` / `ReconciliationView` / `FinalReport` | blocker `code`, `message`, `subject_id`, `kind`; reconciliation `basis`, `clauses_seen`, `unrepresented`, `unmet`, `unverifiable`, `clean`, `notes`; report `status`, `enforced`, `complete`, `blockers`, `checks_ran/passed/failed/stale/not_run`, `requirements_met/total`, `not_rerun`, `reconciliation`, `summary`, `generated_at`, `attempt`, `scope_status` |
| `ScopeDetail` / `EventList` / `CompletionEvent` / `ApprovalBrief` / `VerifyResult` / `CompletionRefusal` | detail `scope`, `contract`, `tasks`, `gates`, `dispatches`, `ownership`, `budget`, `final_report`, `scheduling`, `mode`, `enforcing`, `policy_id`; event list `scope_id`, `count`, `events: Option<Vec<CompletionEvent>>`; event `event_id`, `kind`, `at`, `producer`, `task_id`, `gate_id`, `payload: Option<BTreeMap<String, String>>`; brief `gate_id`, `definition_digest`, `reason`; verify `task_id`, `state`, `passed`, `ran`; refusal `detail`, `code`, `subject`, `findings`, `conflicts` |

**Proactive**

| Model | Fields |
|---|---|
| `ProactiveCandidate` / `ProactiveCandidateEvent` / `ProactiveGoalEvent` / `ProactiveOutcome` | candidate `id`, `dedup_key`, `source`, `source_event_id`, `title`, `summary`, `evidence: serde_json::Value`, `confidence`, `urgency`, `impact`, `risk`, `priority`, `rationale`, `status: String`, `goal_id`, `promoted_goal_id`, `decision_reason`, `snoozed_until`, `expires_at`, `created_at`, `updated_at`, `last_seen_at`; candidate event `id`, `candidate_id`, `event_type`, `from_status`, `to_status`, `details`, `created_at`; goal event `id`, `goal_id`, `sequence`, `kind`, `from_state`, `to_state`, `detail`, `created_at`; outcome `id`, `candidate_id`, `kind`, `source`, `rating`, `detail`, `created_at` |
| `ProactiveSignalReceipt` / `ProactiveSignalEvent` | receipt `id`, `source`, `source_event_id`, `status: String`, `attempts`, `cycle_attempts`, `retry_cycles`, `available_at`, `last_error`, `created_at`, `updated_at`, `deduplicated`; event `id`, `signal_id`, `event_type`, `details`, `created_at` |
| `ProactiveNotificationPreferences` / `ProactiveNotificationReceipt` | preferences `owner_id`, `enabled`, `minimum_priority`, `quiet_start`, `quiet_end`, `timezone`, `updated_at`; receipt `id`, `candidate_id`, `state`, `channel`, `available_at`, `delivered_at`, `last_error`, `created_at`, `updated_at` |
| `ProactiveMetrics` / `ProactiveExecutionBudget` / `GoalTaskPreview` / `PlanDigest` | metrics all counters plus `acceptance_rate`, `dismissal_rate`, `completion_rate`; budget seven `Option<u64>`; preview `id`, `title`, `role`, `state`, `priority`, `acceptance`; digest `plan_digest`, `budget: Option<ProactiveExecutionBudget>` |
| `ProactiveEngineConfig` / `ProactiveEngineStatus` / `ProactiveAdmissionRule` | config `enabled`, `judgment_mode`, `autonomous_mode`, `max_suggestions_per_hour`, `cooldown_minutes`, `model_calls_per_tick`, `policy_version`, `admission`, `raw: serde_json::Map<String, serde_json::Value>` (round-trip); status `enabled`, `kill_switch`, `attention_state: String`, `ticks_run`, `signals_observed`, `cards_emitted`, `cards_batched`, `briefs_rendered`, `anomalies_raised`, `trust_changes`, `dispatched: Option<u64>`, `dispatch_failures: Option<u64>`, `shadow_cards: Option<u64>`, `pending_cards`; rule `id`, `source_id`, `scope`, `explicit_cell`, `inferred_cell` |
| `ProactiveAttentionState` / `ProactiveSignalKind` / `ProactiveAutonomousMode` / `ProactiveJudgmentMode` / `SuperagentOverview` | attention `Engaged`, `Available`, `Away`, `DoNotDisturb`; signal kind the 23-word vocabulary as a newtype over `String` with `is_known`; autonomous `Off`, `Observe`, `ReversibleOnly`, `Full`; judgment `Heuristic`, `ModelAssisted`; overview `needs_person: Vec<SuperagentTicket>`, `active_worker_slots`, `active_human_slots`, `max_worker_slots`, `total_open_tickets` |

## Module layout

### `crates/ui-core/src/settings/`

- `mod.rs` - re-exports; `SettingsState` (active tab, per-resource `Resource<T>`, notice/action error), `Resource<T> { Idle, Loading, Ready(T), Failed { reason } }`.
- `preferences.rs`, `theme_mode.rs`, `appearance.rs` - `PreferenceRead<T> { Ok(Option<T>), Failed { reason } }`, envelope/wrapped-payload unwrapping, `PreferenceTarget` (`ui.theme`, `ui.density`, `composer.model`) with rollback; `ThemeMode` parse/resolve against `prefers_dark`; theme/density/model selection transitions.
- `operator.rs`, `effort.rs` - identity, initials, whitespace-collapsing 64-char normalization, draft/saved comparison; canonical ladder order, aliases, per-model ladder, clamp, options, label, unavailable reason.
- `catalog.rs`, `probes.rs`, `updates.rs`, `voice.rs` - model search/filter predicates, provider category filters, measured-only tab counts; gateway tri-state/online count/tone; update tone/target and version placeholder; capability groups, configured/reported text, yes/no tri-state.

### `crates/ui-core/src/apex/`

- `mod.rs` - re-exports; `ApexState` (status, policy, preview profile, per-tab drafts, notices).
- `profiles.rs`, `chip.rs`, `counts.rs`, `blocks.rs`, `status.rs`, `history.rs` - `ENABLE_PROFILES`, `profile_to_adopt`, `live_rung`; chip view; measured-count/quota/runtime text; block availability with reason; execution summary/evaluator label/session lines; bounded history and timestamps.
- `toggle.rs`, `objective.rs`, `session_control.rs`, `approvals.rs` - server-confirmed toggle state machine (`read`, `begin`, `confirm`, `refuse`); objective preconditions, criteria parsing, ceiling validation; control verbs, acceptance readiness, replan readiness; pending approvals, truncation text, decision outcomes.

### `crates/ui-core/src/completion/`

- `mod.rs` - re-exports; `CompletionState` (posture, list, filters, selected scope, detail, preview, reconciliation, acknowledgement, action notes).
- `ledger.rs`, `freshness.rs`, `posture.rs` - scope/gate/task tones, count/ratio text, `gates_passed_text`; never-checked vs stale vs unknown sentences; posture sentences and check allowlist states.
- `bounds.rs`, `filters.rs`, `refusal.rs`, `finalization.rs` - limit clamps, filter/mode/verdict/reason validation as typed errors; scope/event query building; refusal mapping; guard acknowledgement and enforced-vs-complete labels.

### `crates/ui-core/src/proactive/`

- `mod.rs` - re-exports; `ProactiveState` (per-resource values and failures, agenda filter, plan review map, drafts, busy key, notices).
- `agenda.rs`, `engine.rs` - status tone, metrics rows/percentages, feedback labels, snooze deadline; attention labels with unknown-word preservation, mode labels, kill-switch verb.
- `plans.rs`, `notifications.rs`, `proposal.rs`, `resources.rs` - digest review, approve-then-activate ordering and digest matching; quiet-hours pair and priority validation, receipt tone; evidence JSON parsing and required-field gating; per-key resource error map.

### `crates/ui-sections/src/settings/`

- `mod.rs` - `settings_view(&mut ScreenContext<'_>)`; registers `SectionId` `settings`.
- `header.rs`, `tabs.rs`, `widgets.rs` - gateway badge, refresh, tab strip from config; shared card/row/value-with-absence helpers over `ui-design`.
- `general.rs`, `appearance.rs`, `models.rs` - operator name, workspace profile/update, feature flags; theme cards, density, server-backed suggestions; active model, search/filter, model grid, context windows.
- `providers.rs`, `connectivity.rs`, `diagnostics.rs` - provider filters, key forms, endpoint presets; probe grid, routing overview; integration coverage, cache actions, voice report.

### `crates/ui-sections/src/apex/`

- `mod.rs`, `header.rs` - `apex_view`; cycle/sweep/refresh verbs and disclosures.
- `toggle.rs`, `objective.rs`, `session.rs`, `history.rs`, `contract.rs`, `health.rs`, `cards.rs` - one file per tab plus contract/policy/invariant/approval cards.

### `crates/ui-sections/src/completion/`

- `mod.rs`, `routes.rs` - `completion_view`; routes/durability tab.
- `posture.rs`, `scopes.rs`, `detail.rs`, `rows.rs`, `reports.rs` - posture, filtered list, scope detail, scope/gate/task rows, final report and reconciliation panels.

### `crates/ui-sections/src/proactive/`

- `mod.rs`, `cards.rs` - `proactive_view`; candidate card, plan review, inline JSON previews.
- `engine.rs`, `agenda.rs`, `signals.rs`, `notifications.rs`, `proposal.rs` - one file per tab.

## TDD task list

### Task 1: Settings preferences, operator identity and theme mode

**Files:** create `crates/ui-core/src/settings/{mod,preferences,operator,theme_mode}.rs`, `crates/ui-core/tests/settings_preferences.rs`; modify `crates/ui-core/src/lib.rs`.
**Interfaces:** `PreferenceRead<T>`, `unwrap_preference_value`, `PreferenceTarget`, `OperatorIdentity`, `normalize_operator_name`, `operator_initials`, `identity_from_name`, `draft_label`, `ThemeMode`.
**Tests (exact):** `preference_envelope_payload_is_unwrapped` - `{owner_id:"o1",namespace:"ui.theme",payload:{mode:"light"}}` -> `Ok(Some({mode:"light"}))`; `wrapped_scalar_payload_is_unwrapped` - `{value:null}` -> `Ok(None)`; `object_payload_is_never_unwrapped` - `{value:{mode:"dark"}}` stays `{mode:"dark"}`; `preference_failure_keeps_current_and_names_the_reason` - current `Dark`, failure `"gateway 500"` -> `Dark`, message `theme: gateway 500`; `operator_initials_use_first_and_last_word` - `"Prem Kumar"` -> `"PK"`, `"prem"` -> `"PR"`, `""` -> `"?"`; `operator_name_collapses_whitespace_and_caps_64` - `"  Prem   Kumar  "` -> `"Prem Kumar"`, 70 chars -> 64; `anonymous_identity_is_not_a_name` - `None` -> `name None`, `configured false`, `role "Local operator"`; `unsaved_draft_is_labelled_without_changing_the_greeting` - saved `Prem`, draft `Pre` -> label contains `Unsaved draft`, greeting still `Prem`; `theme_mode_rejects_unknown_words` - `light`/`dark`/`system` accepted, `blue` -> `None`; `system_theme_follows_os_preference` - `System` + `true` -> `Dark`, + `false` -> `Light`.

### Task 2: Effort ladder, catalog filters and probe presentation

**Files:** create `crates/ui-core/src/settings/{effort,catalog,probes,updates,voice}.rs`, `crates/ui-core/tests/settings_catalog.rs`.
**Interfaces:** `canonical_ladder`, `model_effort_ladder`, `clamp_effort`, `effort_options`, `effort_label`, `effort_unavailable_reason`; `matches_model_query`, `is_keyless_free`, `filter_models`, `filter_providers`, `tab_count`; `gateway_badge`, `probe_summary`, `probe_tone`; `update_tone`, `update_target`, `version_badge`; `yes_no`, `configured_or_reported`.
**Tests (exact):** `effort_ladder_orders_by_canonical_rank` - declared `["max","low","medium"]` -> `["low","medium","max"]`; `effort_clamps_to_strongest_at_or_below` - requested `xhigh`, supported `["low","medium","high"]` -> `high`; requested `none` -> `low`; `default_effort_is_not_a_rung` - `Default` -> label `Default`, no rung; `model_with_no_ladder_hides_the_picker_with_a_reason` - -> reason contains `fixed by the provider`; `model_filter_keyless_matches_no_key_free` - catalog `free:alpha` (`no_key_free`), `paid`, `keyless` (`keyless_free`) -> `["free:alpha","keyless"]` in order; `search_matches_id_name_and_provider_case_insensitively` - query `PR` matches name `open prs` and provider `ProviderX`; `provider_filter_is_category_exact` - `KeylessFree` selects only `keyless_free`; `tab_count_is_absent_while_loading_or_failed` - loading -> `None`, failed -> `None`, ready 4 -> `Some(4)`; `probe_null_is_not_reported_and_gray` - `ok None` -> `Not reported`, `Gray`; `gateway_badge_before_first_probe_says_checking` - probing, empty -> `Checking…`, `Gray`; `probe_failure_is_not_zero_of_zero` - failed -> `Subsystem status unavailable`; `update_state_tone_is_known_states_only` - `UPDATE_AVAILABLE` amber, `UP_TO_DATE` green, `CHECK_FAILED` red, `RECOVERY_REQUIRED` red, `WEIRD` gray; `unknown_version_placeholder_is_not_reported` - `"unknown"` -> `version not reported`, never `vunknown`; `yes_no_distinguishes_false_from_absent` - `Some(false)` -> `"no"`, `None` -> `not reported`.

### Task 3: Settings wire models and fixtures

**Files:** create `crates/ui-api/src/models/settings.rs`, `crates/ui-api/tests/settings_models.rs`, `tests/fixtures/api/{settings_models,settings_providers,settings_features,settings_probes,settings_capabilities}.json`; modify `crates/ui-api/src/models.rs`, `lib.rs`.
**Interfaces:** `SubsystemProbe`, `FeatureFlags`, `ProviderCatalogItem`, `ProviderModelRef`, `IntegrationHealth`, `CoverageClass`, `CapabilitiesReport`, `VoiceCapability`, `WakeWord`, `VoiceEngineRow`, `PreferenceEnvelope`, `UpdateIdentity`, `UpdateState`; `SettingsModelError`.
**Tests (exact):** `model_fixture_keeps_absent_capabilities_absent` - `supports_vision` absent -> `None`, not `Some(false)`; `provider_fixture_masked_key_is_optional` - no `masked_key` -> `None`; `feature_flags_absent_block_is_none_per_flag` - missing `browser_control` -> `None` while `agents_api: true` -> `Some(true)`; `probe_fixture_ok_is_three_valued` - rows -> `[Some(true), Some(false), None]`; `capabilities_threshold_absent_stays_none` - wake `threshold` missing -> `None`; `unknown_voice_status_is_preserved` - `"probe_failed"` -> `"probe_failed"` verbatim.

### Task 4: Apex wire models and null-preserving mappers

**Files:** create `crates/ui-api/src/models/apex.rs`, `crates/ui-api/tests/apex_models.rs`, `tests/fixtures/api/{apex_status,apex_mode,apex_sessions,apex_approvals}.json`; modify `models.rs`, `lib.rs`.
**Interfaces:** models from the table above; `ApexStatus::from_value`, `ApexMode::from_value`, `ApexSessionList::from_value`, `ApexApprovals::from_value`; `Quota::from_field`.
**Tests (exact):** `status_fixture_splits_available_blocks` - contract `Available`, fleet `Unavailable`, reason `"fleet store down"`, sessions `Available` total `Some(3)`; `unavailable_session_total_is_none_not_zero` - `total: None`; `mode_fixture_preserves_load_error` - `load_error "store corrupt"`, `enabled false`; `quota_null_is_unlimited_and_absent_is_unknown` - `max_tool_calls: null` -> `Unlimited`, missing `max_replans` -> `Unknown`, `max_total_tokens: 500` -> `Value(500)`; `approvals_truncated_is_derived_from_returned_and_count` - returned 200, count 500 -> `true`; `sessions_fixture_keeps_null_cycle_count` - `cycle_count: null` -> `None`; `unknown_profile_word_stays_a_string` - `"wizard"` -> profile `"wizard"`; `acceptance_passed_absent_is_none` - -> `None`.

### Task 5: Apex pure logic

**Files:** create `crates/ui-core/src/apex/{mod,profiles,chip,counts,blocks,status,history}.rs`, `crates/ui-core/tests/apex_logic.rs`.
**Interfaces:** `ENABLE_PROFILES`, `profile_to_adopt`, `live_rung`, `apex_chip_view`, `measured_count`, `quota_text`, `block_state`, `execution_summary`, `evaluator_label`, `session_timestamp`, `validate_history_limit`.
**Tests (exact):** `enable_profiles_exclude_off` - exactly `[Assist, Autonomous, ApexMax]`; `profile_to_adopt_refuses_off_and_unknown` - `off` -> `None`, `assist` -> `Some(Assist)`, `wizard` -> `None`; `chip_read_failure_is_unknown_not_off` - read error `timeout` -> `Unknown`, state `unknown`; `chip_load_error_beats_enabled_true` - `load_error "corrupt"`, enabled true -> `Unknown`; `chip_enabled_without_contract_is_degraded` - enabled true, contract false, profile `assist` -> `Degraded`, state `ON`; `chip_off_hides_retained_profile` - enabled false, profile `apex_max` -> state `OFF`, profile `""`; `measured_count_keeps_zero_and_absence` - `Some(0)` -> `"0"`, `None` -> `"unreported"`; `successful_run_is_never_called_verified` - awaiting_verification + success -> contains `still unverified`, completed -> `Acceptance passed`; `live_rung_marks_nothing_for_unreadable_mode` - `load_error` -> `None`, disabled -> `Some(Off)`; `history_limit_window_is_enforced` - 0 -> `Err`, 200 -> `Ok`, 201 -> `Err`; `session_timestamp_absent_is_not_reported` - `None` -> `Time not reported`.

### Task 6: Apex toggle, objective and session-control state machines

**Files:** create `crates/ui-core/src/apex/{toggle,objective,session_control,approvals}.rs`, `crates/ui-core/tests/apex_flows.rs`.
**Interfaces:** `ToggleState { mode: Option<ApexMode>, pending: Option<bool>, load_error: Option<String> }` with `apply_read`, `begin_write`, `confirm`, `refuse`; `ObjectiveDraft`, `objective_preconditions`, `parse_criteria`, `parse_ceilings`, `acceptance_can_submit`, `replan_ready`, `pending_approvals`.
**Tests (exact):** `toggle_never_flips_before_confirmation` - `begin(true)` renders previous `false`, `confirm(enabled true)` -> `true`; `refused_write_leaves_toggle_and_carries_reason` - `refuse("403")` -> unchanged, error `403`; `non_durable_write_is_disclosed` - `durable false` -> notice key `apex.mode.not_durable`; `enabled_without_contract_is_flagged` - -> warning key `apex.mode.contract_gap`; `dispatch_refused_when_apex_off` - enabled false -> `ObjectiveError::ApexOff`; `dispatch_refused_when_contract_grants_nothing` - enabled true, contract false -> `ContractNotGranted`; `dispatch_refused_with_existing_live_session` - previous dispatch `running` -> `SessionAlreadyActive { id: "s-1" }`; `failed_session_is_replaceable` - dispatch failed + run `error` -> `Ok`; `criteria_are_required_and_blank_lines_dropped` - `"a\n\nb"` -> `["a","b"]`, `""` -> `CriteriaRequired`; `ceilings_must_be_positive_integers` - `"0"`, `"-1"`, `"1.5"` -> `InvalidCeiling`, `"100000"` -> `Ok`; `acceptance_needs_every_criterion_with_evidence` - 2 criteria, one missing evidence -> `Err` naming `2`; `acceptance_submits_only_in_awaiting_verification` - active + awaiting_verification + success -> `true`, run `returned` -> `false`; `replan_requires_failed_dispatch_reason_and_ack` - no ack -> `false`, all present -> `true`.

### Task 7: Completion wire models and fixtures

**Files:** create `crates/ui-api/src/models/completion.rs`, `crates/ui-api/tests/completion_models.rs`, `tests/fixtures/api/{completion_health,completion_checks,completion_scopes,completion_scope_detail,completion_final_report,completion_refusal}.json`; modify `models.rs`, `lib.rs`.
**Interfaces:** completion models from the table above; `CompletionHealth::from_value`, `ScopeList::from_value`, `ScopeDetail::from_value`, `FinalReport::from_value`, `CompletionRefusal::from_value`.
**Tests (exact):** `scope_list_null_rows_stays_null` - `scopes: null` -> `None`; `scope_summary_absent_counts_are_none` - no `gates_passed` -> `None`; `gate_without_evidence_keeps_none` - `latest_evidence: null` -> `None`; `approval_liveness_absent_is_none` - -> `None`; `final_report_enforced_false_is_preserved` - -> `Some(false)`; `refusal_findings_and_conflicts_are_typed` - code `contract_invalid`, 2 findings, conflicts `["path/a"]`; `event_payload_non_string_table_is_none` - one non-string value -> `None`; `health_unreadable_ledger_keeps_error` - readable false, error `permission denied`, count `None`.

### Task 8: Completion ledger logic

**Files:** create `crates/ui-core/src/completion/{mod,ledger,freshness,bounds,refusal,finalization,posture,filters}.rs`, `crates/ui-core/tests/completion_logic.rs`.
**Interfaces:** `scope_tone`, `gate_tone`, `task_tone`, `completion_count_text`, `ratio_text`, `gates_passed_text`, `freshness_text`, `clamp_scope_limit`, `clamp_event_limit`, `assert_status_filter`, `assert_verify_mode`, `assert_review_verdict`, `assert_reason`, `finalize_enabled`, `enforcement_label`, `posture_lines`, `build_scope_list_path`.
**Tests (exact):** `clamp_scope_limit_mirrors_server_window` - `None` -> 100, `Some(0)` -> 1, `Some(7331)` -> 500; `clamp_event_limit_mirrors_server_window` - `None` -> 200, `Some(0)` -> 1, `Some(9000)` -> 2000; `unknown_status_filter_names_the_allowed_set` - `wizard` -> `Err` containing `wizard` and `planning`; `unknown_verify_mode_is_refused` - `magic` -> `Err`; `unknown_review_verdict_is_refused` - `maybe` -> `Err`; `reason_bounds_are_the_servers` - `""` -> `Err` `1-2000`, 2001 chars -> `Err`, 2000 -> `Ok`; `waived_gate_is_never_green` - `waived` -> `NotPassed`; `stale_pass_is_attention_not_success` - passed + stale -> `Attention`; `returned_task_is_not_verified` - `returned` -> `Info`, never `Verified`; `null_count_reads_not_reported` - `None` -> `not reported`, `Some(0)` -> `0`; `ratio_needs_both_sides` - `(Some(2), None)` -> `not reported`, `(Some(2), Some(3))` -> `2/3`; `gates_passed_absent_is_not_reported` - -> `not reported`; `finalize_is_disabled_until_acknowledged` - false -> disabled, true -> enabled; `observe_mode_decision_is_recorded_not_applied` - enforced false -> `decision recorded, status unchanged`; `complete_false_renders_blockers_as_the_answer` - 2 blockers -> both codes shown, no error tone; `freshness_separates_never_checked_from_stale` - no evidence -> never-checked sentence, stale -> contains `cannot answer for work done since`; `health_unreadable_names_the_reason` - readable false -> reason shown, counts `not reported`.

### Task 9: Proactive wire models and fixtures

**Files:** create `crates/ui-api/src/models/proactive.rs`, `crates/ui-api/tests/proactive_models.rs`, `tests/fixtures/api/{proactive_candidates,proactive_engine,proactive_signals,proactive_metrics,proactive_preferences}.json`; modify `models.rs`, `lib.rs`.
**Interfaces:** proactive models from the table above; `rows`, `engine_status_from_value`, `engine_config_from_value`, `metrics_from_value`, `preferences_from_value`.
**Tests (exact):** `list_envelope_data_is_unwrapped` - `{data:[...]}` -> 2 rows; `bare_array_is_tolerated` - same 2 rows; `engine_optional_counter_absent_is_none` - `dispatched` missing -> `None`, `ticks_run` missing -> 0; `attention_state_unknown_word_is_kept` - `hyped` -> `hyped`; `metrics_absent_block_is_none` - `{}` -> `None`; `preferences_quiet_bounds_are_optional` - `quiet_start: null` -> `None`; `signal_status_unknown_word_is_preserved` - `leased` -> `leased`; `plan_budget_absent_is_none` - -> `None`.

### Task 10: Proactive agenda, engine, plans, notifications and proposal logic

**Files:** create `crates/ui-core/src/proactive/{mod,agenda,engine,plans,notifications,proposal,resources}.rs`, `crates/ui-core/tests/proactive_logic.rs`.
**Interfaces:** `proactive_status_tone`, `metrics_rows`, `percent_text`, `attention_label`, `kill_switch_verb`, `validate_preferences`, `parse_evidence`, `PlanReview`, `ResourceMap<T>`.
**Tests (exact):** `proactive_status_tone_unknown_is_gray` - `weird` -> `Gray`; `metrics_percent_rounds_to_whole` - 0.812 -> `81%`, 0.126 -> `13%`; `attention_label_known_and_unknown` - `engaged` -> `Engaged`, `hyped` -> `hyped (unrecognized server state)`; `empty_attention_state_reads_not_reported` - `""` -> `not reported`; `kill_switch_button_reflects_state` - engaged -> `Resume Engine`, else `Engage Kill-Switch`; `quiet_hours_require_both_bounds` - start set/end empty -> `Err`, both set -> `Ok`, neither -> `Ok`; `minimum_priority_is_bounded` - `-1` -> `Err`, `101` -> `Err`, `50` -> `Ok`; `evidence_must_be_valid_json` - `{` -> `Err` naming the parse failure, `[]` -> `Ok`; `resources_fail_independently` - agenda `Err`, signals `Ok(2)` -> agenda `Failed`, signals `Ready(2)`; `activation_requires_approval_of_the_same_digest` - approved `d1`, activate `d2` -> `Err(DigestMismatch)`, `d1` -> `Ok`; `plan_review_resets_approval` - approve `d1`, new digest `d2` -> not approved; `snooze_deadline_is_one_day_ahead` - injected now + 86 400 s; `feedback_labels_are_lowercased` - `Useful` -> `useful`; `receipt_without_error_has_no_error_line` - `None` -> no line, `Some` -> the line.

### Task 11: Settings views

**Files:** create `crates/ui-sections/src/settings/{mod,header,tabs,general,appearance,models,providers,connectivity,diagnostics,widgets}.rs`, `crates/ui-sections/tests/settings_view.rs`.
**Interfaces:** `settings_view(&mut ScreenContext<'_>) -> SectionResponse`; per-tab render fns; `SettingsAction { SelectTab, Refresh, SaveName, ClearName, SetTheme, SetDensity, SelectModel, SaveProviderKey, RemoveProviderKey, AddCustomModel, ApplyUpdate }`.
**Tests (exact, kittest):** `settings_six_tabs_render_in_config_order` - General, Appearance, Models, Providers & Keys, Connectivity, Diagnostics; `gateway_badge_shows_connected_when_probe_ok` - -> `Connected (HTTP 200)`; `unreadable_theme_preference_keeps_selection_and_shows_reason` - read fails -> theme card selection unchanged, error contains `theme:`; `operator_draft_does_not_change_greeting` - saved `Prem`, typed `Pre` -> greeting still `Prem`; `clear_name_returns_to_anonymous` - click Clear -> `No name set`; `model_search_empty_state_is_distinct_from_empty_catalog` - 3 models, query `zzz` -> `No models match this filter`, not `No models listed`; `provider_catalog_failure_is_not_empty_catalog` - error -> failure text, no `No providers declared`; `secret_input_toggles_visibility` - masked -> toggle -> plaintext; `custom_preset_fills_endpoint_fields` - Ollama preset -> base URL from fixture endpoints config; `probe_unknown_renders_gray_not_red` - `ok null` -> `Not reported`; `voice_disabled_says_disabled_not_missing_models` - enabled false -> `voice disabled (voice.enabled=false)`.

### Task 12: Apex views

**Files:** create `crates/ui-sections/src/apex/{mod,header,toggle,objective,session,history,contract,health,cards}.rs`, `crates/ui-sections/tests/apex_view.rs`.
**Interfaces:** `apex_view(&mut ScreenContext<'_>) -> SectionResponse`; `ApexAction { SelectTab, Refresh, RunCycle, Sweep, ToggleMode, PreviewProfile, CreateAndDispatch, Control, Steer, Replan, SubmitAcceptance, DecideApproval }`.
**Tests (exact, kittest):** `toggle_error_says_unknown_not_off` - read fails -> `APEX state unknown`, no OFF badge; `toggle_renders_server_confirmed_state_only` - ON, click turn off while pending -> still ON, after confirm -> OFF; `durable_false_notice_is_shown` - -> notice; `apex_six_tabs_render_in_config_order` - Autopilot, Objective, Session, History, Contract, Health; `objective_dispatch_requires_criteria` - empty -> error, no dispatch; `session_successful_run_still_shows_unverified` - awaiting_verification + success -> `still unverified`; `acceptance_submit_requires_all_evidence` - missing -> error naming criterion 2; `approval_reject_is_not_success` - Reject -> notice says stays parked; `history_count_is_not_zeroed` - count `None` -> `unreported`; `unavailable_contract_shows_reason` - `fleet store down` shown; `drift_notice_appears_for_mismatched_contract` - -> notice contains digest; `cycle_without_session_explains_why` - no active session -> sentence, no request sent.

### Task 13: Completion views

**Files:** create `crates/ui-sections/src/completion/{mod,posture,scopes,detail,routes,rows,reports}.rs`, `crates/ui-sections/tests/completion_view.rs`.
**Interfaces:** `completion_view(&mut ScreenContext<'_>) -> SectionResponse`; `CompletionAction { SelectTab, Refresh, SetStatusFilter, SetPageSize, Inspect, Close, Start, Schedule, Recover, Cancel, DispatchTask, VerifyTask, BlockTask, RunGate, ReviewGate, ApproveGate, Finalize, Acknowledge }`.
**Tests (exact, kittest):** `four_tabs_render_in_config_order` - Posture, Scopes, Scope detail, Routes; `waived_gate_renders_gray_with_waiver_reason` - -> gray badge + reason; `stale_pass_explains_it_cannot_answer_for_new_work` - -> sentence; `returned_task_badge_is_not_verified` - -> `returned`; `finalize_disabled_until_acknowledged` - off -> disabled, on -> enabled; `preview_is_labelled_enforced_false` - -> label; `enforced_false_badge_says_decision_recorded` - -> badge; `null_scopes_renders_no_list_state` - -> `The Gateway sent no scope list`; `empty_scopes_renders_no_match_state` - -> `No scopes match this filter`; `page_size_options_come_from_config` - `25,50,100,250,500`; `reviewer_missing_disables_gate_controls` - empty -> Approve/Review disabled with reason.

### Task 14: Proactive views

**Files:** create `crates/ui-sections/src/proactive/{mod,engine,agenda,signals,notifications,proposal,cards}.rs`, `crates/ui-sections/tests/proactive_view.rs`.
**Interfaces:** `proactive_view(&mut ScreenContext<'_>) -> SectionResponse`; `ProactiveAction { SelectTab, Refresh, SetStatusFilter, SaveEnginePolicy, SetAttention, ToggleKillSwitch, EmitSignal, Feedback, Accept, Snooze, Dismiss, Promote, ReviewPlan, ApprovePlan, ActivatePlan, DeleteTask, RetrySignal, SavePreferences, CreateProposal }`.
**Tests (exact, kittest):** `five_tabs_render_in_config_order` - Engine, Agenda, Signals, Notifications, New proposal; `failed_agenda_read_does_not_blank_signals` - agenda error + 2 signals -> agenda error node, 2 signal rows; `kill_switch_verb_reflects_state` - engaged -> `Resume Engine`; `unrecognized_attention_state_is_offered_verbatim` - `hyped` -> option `hyped (unrecognized server state)`; `invalid_evidence_json_blocks_proposal` - `{` -> `Add to agenda` disabled and error shown; `proposal_requires_title_summary_dedup` - each missing -> disabled; `plan_activation_waits_for_approval` - before approve -> Activate disabled, after -> enabled; `quiet_hours_pair_error_is_stated` - start set, end empty -> error; `receipt_error_is_rendered` - `last_error` shown; `tab_count_is_absent_when_resource_failed` - agenda failed -> no count.

### Task 15: Snapshot matrix, diagnostics and agent stories

**Files:** create `crates/ui-sections/tests/subsystem_snapshots.rs`, `rust-frontend/tests/scripts/{settings_persistence,apex_toggle,completion_finalize,proactive_agenda}.json`.
**Interfaces:** `AppHarness` and `SnapshotStore` from `ui-verify`; `phoenix-ui-verify --script` stories.
**Tests (exact):** `subsystem_snapshot_matrix_has_no_diagnostics` - all 66 snapshots produce empty `diagnose` for every configured code; `settings_theme_persist_story_rolls_back_on_failure` - scripted write failure -> selection kept, error shown; `apex_toggle_story_shows_only_confirmed_state` - click on -> pending label, confirm -> ON; `completion_finalize_story_requires_acknowledgement` - click before ack -> 0 finalize calls, after ack -> 1; `proactive_agenda_story_keeps_other_panels` - agenda fails -> signals still 2 rows.

## Snapshot matrix

- Themes: `phoenix-dark`, `phoenix-light` (`config/themes/*.toml`); scales (`pixels_per_point`): `1.0`, `1.5`, `2.0`; viewports: `1400x900` (default window), `1024x768` (narrow workspace boundary), `960x600` (minimum window).
- The exact set is the cartesian product - 18 combinations per screen (2 themes × 3 scales × 3 viewports), suffixed `s{scale}_{width}x{height}`: `s100_1400x900`, `s150_1400x900`, `s200_1400x900`, `s100_1024x768`, `s150_1024x768`, `s200_1024x768`, `s100_960x600`, `s150_960x600`, `s200_960x600`.

- **Tier A, all 18 combinations (54 PNGs):** `settings_general`, `apex_autopilot`, `completion_posture`.
- **Tier B, dark+light at 1.0/1400x900 only (12 PNGs):** `settings_models`, `settings_providers`, `apex_contract`, `completion_detail`, `proactive_engine`, `proactive_agenda`.
- Naming: the shared `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`; here `<subsystem>` is the section (`settings`, `apex`, `completion`, `proactive`) and `<state>` is `{screen}` (for example `apex/phoenix-dark_1.5_1024x768_autopilot.png`). The `s{scale}_{width}x{height}` suffix in the text above is the `<scale>_<viewport>` component.
- Policy: threshold `0.6`, max failed pixels `0` from `[verification]`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **66 golden PNGs**.

## Acceptance criteria

- `cargo test --workspace` exits 0 in `rust-frontend/` with every subsystem test counted; a filter that matches nothing is a failure, not a pass. `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` also exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` exits 0 with no diagnostics from any configured code.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings in `ui-sections/src` or `ui-app/src`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No new `unsafe`, `#[allow]`/`#[expect]`, `unwrap`/`expect`/`panic!`, no suppressed diagnostics, no skipped or weakened tests.
- All 66 snapshots reviewed against the matrix; no unreviewed `.new.png` remains.

## Soft-coding table

| Value | Owner | Consumer |
|---|---|---|
| Section ids, tab ids/labels/order for all four sections | `config/ui.toml` `[sections.*]` + `config/copy.toml` | tabs, `SectionRegistry` |
| Model filters, provider filters, status filters, verify modes, review verdicts, attention states, signal kinds | `config/ui.toml` `[sections.*]` vocabularies | `ui-core::*` predicates |
| Scope page sizes `25,50,100,250,500`; scope limit default `100` max `500`; event limit default `200` max `2000`; reason bounds `1-2000` | `[sections.completion]` | list/detail routes |
| APEX and Proactive poll `30000` ms; APEX session history limit `50` max `200`; approval backlog display cap; candidate rows `100` | `[sections.apex]`, `[sections.proactive]` | refresh timers, list requests |
| Proactive retry cycles `3`, snooze `86400000` ms, engine row limits | `[sections.proactive]` | signal card, agenda |
| APEX mission ceiling defaults `100000` tokens, `200` tool calls, `60` minutes | `[sections.apex]` | objective form |
| Notice timeout `4000` ms; acceptance evidence max `4000`; replan reason max `1000`; operator name max `64` | `[sections.settings]` | notices, forms |
| Local endpoint presets (Ollama, LM Studio, vLLM) and every gateway route template | `config/endpoints.json` + `[api.routes]` | providers tab, `ui-api::client` |
| Colors, spacing, radius, typography, motion, status tones | `config/themes/*.toml` via `TokenSet` | every view |
| Every label, counter, error, tooltip, empty state, tab name, badge, notice | `config/copy.toml` (`settings.*`, `apex.*`, `completion.*`, `proactive.*`) | `CopyCatalog::get` |
| Snapshot/story/fixture dirs, diagnostic codes, threshold, max failed pixels | `[verification]` (existing) | `ui-verify` |

## Foundation integration points

- `UiConfig` - each section reads `[sections.*]`, `[limits]`, `[api]` and `[verification]` through it; this plan adds fields at the owner (`ui-core::config`), never a second config file.
- `TokenSet` - every visual value; new semantic tones (pass, attention, danger, neutral) are added to `ui-design::tokens` and the theme TOML, never inline.
- `CopyCatalog` - every string; a missing key surfaces as `CopyError::Missing { key }` instead of an empty label.
- `ScreenContext` - each `*_view` receives `&mut ScreenContext<'_>` and borrows `ui`, `tokens`, `copy`, `state`, `limits`; it is never stored.
- `AppHarness` - the kittest wrapper `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) drives flows, diagnostics and snapshots; raw `egui_kittest::Harness` keeps its own name; no bespoke harness.
- `ApiClient` - the only network boundary; `ui-sections` holds no reqwest and no endpoint literal.
- `SectionId`/`SectionRegistry` - `SectionRegistry::register(id, renderer)` registers the four sections `settings`, `apex`, `completion` and `proactive` from `config/ui.toml` navigation, not hardcoded.
- `AppState` - per-section state (`SettingsState`, `ApexState`, `CompletionState`, `ProactiveState`) lives there; views receive it through `ScreenContext` and emit typed actions.
- No module redefines these; extensions happen at the named owner and keep the foundation names.
- `Resource<T>` is a per-read envelope that projects into the shared `ui_core::read::ReadState<T>` (design-system owner) for rendering; it is not a second read-state enum.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan owns `settings`, `apex`, `completion` and `proactive`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
