# War Room and deliberation subsystem plan

**Subsystem:** War Room & deliberation - the two routed views the triage groups here: `warroom` (the enterprise-preview War Room with six domains and the live coordination panel) and `deliberation` (war-room runs, quorum evidence, analytics, trigger policy), plus the shared council model the Messages ActivityPanel consumes.
**Plan id:** `2026-12-18-war-room-deliberation`
**Foundation plan:** [2026-12-18-rust-frontend-egui-rewrite](../2026-12-18-rust-frontend-egui-rewrite.md)
**Old reference:** `frontend/` (React 19 + Tauri), strictly read-only.

**Goal:** Port both routed views into `rust-frontend/` as egui 0.38 composition over pure, tested `ui-core` logic and typed `ui-api` models, preserving every honesty rule of the old UI: six independent enterprise reads never collapse into one blank tab, synthetic preview numbers never read as measured execution, a failed coordination read is never an empty board, an unreported lease or quorum is never rendered as a measured zero, and agreement is never called verification.

**Architecture:** `ui-api` owns the war-room, enterprise-preview and group-coordination wire models plus their route clients; `ui-core::war_room` owns the pure derivations and two reducers (`DeliberationState`, `CoordinationState`) plus the enterprise preview section state; `ui-sections::war_room` owns only egui composition over `ui-design` primitives and emits typed actions; `ui-verify` drives kittest flows, diagnostics and snapshots. Views hold no business state: both reducers live in `AppState` and every panel reads through `ScreenContext`.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_extras 0.38; egui_kittest 0.38 (tests only); serde + toml; reqwest + tokio reached only through `ui-api`; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`.

**Spec:** Old reference `frontend/src/components/sections/{WarRoomSection,WarRoomRunsSection,GroupCoordinationPanel}.tsx`, `frontend/src/lib/{war-room,war-room-model,war-room-view,enterprise,group-coordination,group-coordination-model,deliberation}.ts`; foundation plan Global Constraints, File Structure, Soft-Coding Policy and the Subsystem rollout table.

## Global Constraints

- **Soft coding only:** no color, size, radius, font, motion constant, user-visible string, route, endpoint, timeout, retry count, limit, diagnostic code or feature toggle appears as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`.
- Rust 1.99.1 via `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: stop after the verification step; committing requires separate operator authorization.
- `frontend/` is read-only: no edits, moves, deletes or regeneration.

## Review Focus

1. **Per-read failure honesty** - the War Room issues six independent enterprise reads; one failed route must blank exactly its own tab with its own named reason, never all six, and must keep its last good payload beside a stale warning.
2. **Agreement is not correctness** - quorum is never rendered as verification, `unverified`/`unscreened`/`unknown` stay distinct from clean or closed, and a dissent or isolation count is never hidden behind a green badge.
3. **Liveness truthfulness** - the coordination "live" chip reports the last *successful* read, a failed poll keeps the old board and its age, and only `crashed` (never `unresponsive`) unlocks reclaim.
4. **Selection races** - opening run A then B must let only B write state; a failed transcript read must not blank a run that loaded; a failed poll must not clear a board.
5. **Density at the boundaries** - six tab domains, two-column claims boards and long quorum/transcript stacks must stay legible at 760 px and at 1.5x/2x scale; text is never clipped and counts always match the rows beneath them.

## Old-reference inventory

- `frontend/src/components/sections/WarRoomSection.tsx` (1,169 lines) - enterprise preview host: header with heartbeat/refresh, six tab domains, synthetic disclaimer, collapsed preview telemetry, per-section read errors with retry, RFC create/detail/debate, treasury breakers, sprint stepping, council releases and signatures.
- `frontend/src/components/sections/GroupCoordinationPanel.tsx` (1,044 lines) - the measured coordination tab: room picker with a bounded discovery ladder, two-axis member rows, claims board grouped by subject, conflict index, assignment form, release/reclaim/reconcile, live poll and last-read chip.
- `frontend/src/components/sections/WarRoomRunsSection.tsx` (1,105 lines) - Deliberation view: runs list, create-room form, run evidence (lifecycle, contribution, synthesis, taint, dissent, stages/quorum/receipts, transcript), analytics, trigger policy with a read-only probe.
- `frontend/src/lib/war-room.ts` (309 lines) - war-room routes and backend record to domain mapping; a failed read throws, never an empty list.
- `frontend/src/lib/war-room-model.ts` (373 lines) - the honesty vocabulary and pure helpers (lifecycle, tones, draft bounds, summary, duration, dissent).
- `frontend/src/lib/war-room-view.ts` (279 lines) - tab ids/labels, provenance chips, tab-to-read map, server-count badges, section error/empty titles, data presence, strip provenance.
- `frontend/src/lib/enterprise.ts` (320 lines) - enterprise preview models and 17 routes (telemetry, hierarchy, RFCs, treasury, missions, council, heartbeat, benchmark, sign, promote).
- `frontend/src/lib/group-coordination.ts` (131 lines) - coordination routes (coordination, tree, claim create/release/reclaim, reconcile) and the conflict index.
- `frontend/src/lib/group-coordination-model.ts` (473 lines) - activity/health axes, reclaim rules, room headline, urgency order, subject grouping, assignment mirror, lease/expiry and last-read derivations.
- `frontend/src/lib/deliberation.ts` (35 lines) - council strategy vocabulary and two POSTs; shared with the Messages plan's ActivityPanel, owned once in `ui-core::war_room::council`.
- Shared primitives consumed but owned elsewhere: `components/patterns` (PageHeader, PageTabs, SettingsCard, StateBoundary), `components/ui` (Badge, Btn, StatCard, Notice, EmptyState, ErrorBox, SkeletonList, Field, inputCls), `primitives/overlays/ConfirmDialog`, `lib/http.ts`, `lib/groups-tree.ts` (`GroupTreeNode`, reused by the room picker).

## Typed API models (`ui-api`)

Extend `ui_api::models` at its owner. Field names below are Rust names; absent server fields are `Option`, and an unknown enum word is preserved with the reported word, never snapped to a real state.

| Model | Fields |
|---|---|
| `WarRoomListItem` | `run_id`, `room`, `status: RunStatus`, `strategy: Option<String>`, `topic: Option<String>`, `started_at: Option<String>`, `finished_at: Option<String>`, `tainted: Option<bool>`, `verification: Option<Verification>`, `error: Option<String>` |
| `WarRoomRun` | `run_id`, `room`, `status: RunStatus`, `lifecycle: WarRoomLifecycle`, `strategy`, `strategy_rationale`, `topic: Option<String>`, `synthesis: Option<String>`, `error`, `failure_reason`, `started_at`, `finished_at`, `killed_by`, `stages: Vec<StageResult>`, `minority_dissent: BTreeMap<String, BTreeMap<String, String>>`, `taint_findings: Vec<TaintFinding>`, `tainted: bool`, `final_quorum: Option<QuorumDecision>`, `transcript_errors: Vec<String>`, `receipt_loss: Vec<String>`, `verification: Option<Verification>`, `error_detail: Option<String>` |
| `StageResult` | `name`, `status`, `budget: BTreeMap<String, f64>`, `receipts: Vec<MemberReceipt>`, `quorum: Option<QuorumDecision>`, `synthesis`, `error`, `started_at`, `finished_at` |
| `MemberReceipt` | `stage`, `participant`, `status`, `output`, `error`, `error_type`, `duration_ms: Option<f64>`, `seq: u64`, `persistence_error`, `claims: Vec<String>`, `self_confidence: Option<f64>`, `taint: Taint`, `taint_categories: Vec<String>`, `model_id`, `tainted: bool` |
| `QuorumDecision` | `stage`, `policy: String`, `policy_parsed: Option<WarRoomPolicy>`, `required_votes`, `eligible_voters`, `agree`, `disagree`, `amend`, `total_votes`, `passed: bool`, `proposal_id`, `engine_status`, `engine_agrees_with_policy: bool`, `consensus: Option<Consensus>`, `collusion: Option<CollusionSignal>`, `taint_findings: Vec<TaintFinding>`, `human_line` |
| `Consensus` | `agreeing`, `dissenting`, `isolated`, `unparsed`, `agreed_claims`, `dissent_text: BTreeMap<String, String>`, `correlated_groups: BTreeMap<String, Vec<String>>`, `correlation_adjusted: bool`, `agreement_ratio: f64` |
| `CollusionSignal` | `flagged: bool`, `similarity: f64`, `reasons`, `redundant_members` |
| `TaintFinding` | `stage`, `participant`, `taint: Taint`, `categories` |
| `WarRoomTranscript` | `run_id`, `room`, `count: u64`, `gap_free: bool`, `messages: Vec<TranscriptMessage>` |
| `TranscriptMessage` | `seq: Option<u64>`, `author: Option<String>`, `body: Option<String>`, `kind: Option<String>`, `created_at: Option<String>`, `metadata: Option<serde_json::Value>`, `unparsed: Option<String>` |
| `WarRoomAnalytics` | `runs`, `unreadable`, `by_status: BTreeMap<String, u64>`, `by_strategy: BTreeMap<String, u64>`, `tainted_runs`, `stages_with_dissent`, `total_agreeing_members`, `duration_seconds: DurationStats` |
| `DurationStats` | `count: u64`, `p50: f64`, `p95: f64`, `max: f64` |
| `TriggerPolicy` | `enabled`, `require_interactive`, `min_risk`, `min_difficulty`, `open_on_contested`, `cooldown_seconds`, `duplicate_window_seconds`, `max_rooms_per_turn`, `human_only_strategies`, `require_confirmation` |
| `TriggerDecision` | `open_room: bool`, `strategy`, `difficulty`, `risk`, `gate`, `rationale`, `duplicate_of: Option<String>`, `needs_confirmation: bool`, `roster_models`, `blockers` |
| `ContributionDraft` / `ContributionReceipt` | draft `author`, `stance: WarRoomStance`, `body`; receipt `id: Option<String>`, `round: Option<u32>`, `agreed: bool`, `room_state: Option<String>` |
| `EnterpriseTelemetry` | `heartbeat_cycle`, `uptime_seconds`, `csuite_status: BTreeMap<String, String>`, `departments_count`, `active_workers_count`, `active_rfcs_count`, `approved_rfcs_count`, `active_sprints_count`, `tasks_completed_count`, `treasury_overall_burn_rate_tpm`, `treasury_circuit_breakers_tripped`, `system_latency_p95_ms: Option<f64>`, `security_posture_score: Option<f64>`, `holdout_pass_rate_percent: Option<f64>`, `latest_release_version: Option<String>`, `stagnation_recovery_status`, `last_heartbeat_timestamp` |
| `EnterpriseHierarchy` | `sane: Option<bool>`, `chiefs: Option<Vec<EnterpriseChief>>`, `enterprise_name: Option<String>`, `csuite: Option<Vec<OrgNode>>`, `departments: Option<Vec<DepartmentHierarchy>>`, `total_headcount: Option<u64>`, `roles: Option<Vec<OrgNode>>` |
| `EnterpriseChief` / `OrgNode` | chief `chief`, `reports_to: Option<String>`, `may_act_alone: bool`; node `node_id`, `bot_name`, `title`, `role_type`, `department`, `reports_to: Option<String>`, `subordinates`, `contract: CapabilityContract`, `status` |
| `CapabilityContract` | `contract_id`, `role_id`, `title`, `department`, `clearance`, `capabilities`, `max_concurrency`, `decision_authority`, `active` |
| `DepartmentHierarchy` | `dept_id`, `name`, `department_type`, `lead_bot_name`, `lead_title`, `workers: Vec<OrgNode>`, `capabilities`, `token_budget`, `token_spent`, `burn_rate_tpm`, `circuit_breaker_active` |
| `EnterpriseRfc` | `rfc_id`, `title`, `author_bot`, `department`, `status: RfcStatus`, `summary`, `proposal_content`, `affected_departments`, `reviews: Vec<RfcReview>`, `debate_thread: Vec<DebateArgument>`, `consensus_score: f64`, `gating_passed: bool`, `gating_reason`, `created_at`, `updated_at` |
| `RfcReview` / `DebateArgument` | review `review_id`, `reviewer_bot`, `department`, `verdict: ReviewVerdict`, `epistemic_confidence`, `argument`, `created_at`; argument `argument_id`, `speaker_bot`, `department`, `stance: DebateStance`, `claim`, `evidence`, `counter_to_id: Option<String>`, `epistemic_weight`, `created_at` |
| `TreasuryTelemetry` / `TreasuryAllocation` | telemetry `total_allocated_tokens`, `total_spent_tokens`, `total_balance_tokens`, `overall_burn_rate_tpm`, `active_circuit_breakers_count`, `average_roi_velocity`, `departments`; allocation `dept_id`, `department_name`, `allocated_tokens`, `spent_tokens`, `balance_tokens`, `burn_rate_tpm`, `roi_velocity`, `circuit_breaker_active`, `circuit_breaker_threshold_tpm` |
| `MissionPipeline` / `MissionEpic` | pipeline `epics`, `sprints`; epic `epic_id`, `title`, `target_department`, `status` |
| `DagSprint` / `DagTask` | sprint `sprint_id`, `spec_id`, `title`, `tasks`, `topology_layers: Vec<Vec<String>>`, `status: SprintStatus`, `progress_percent`; task `task_id`, `title`, `assigned_bot`, `department`, `dependencies`, `status: TaskStatus`, `definition_of_done`, `dod_verified`, `execution_output`, `estimated_tokens` |
| `ReleaseCandidate` / `CryptographicSignature` | release `release_id`, `version`, `component`, `description`, `diff_hash`, `holdout_benchmark_score`, `holdout_passed`, `security_scan_passed`, `architecture_approved`, `signatures`, `status: ReleaseStatus`, `promoted_at: Option<f64>`, `created_at`; signature `signature_id`, `signatory_role`, `signatory_bot`, `signature_hash`, `payload_digest`, `timestamp`, `verified` |
| `EnterpriseRfcDraft` / `RfcReviewDraft` / `DebateArgumentDraft` | rfc `title`, `author_bot`, `department`, `summary`, `proposal_content`, `affected_departments`; review `reviewer_bot`, `department`, `verdict`, `argument`, `epistemic_confidence`; argument `speaker_bot`, `department`, `stance`, `claim`, `evidence` |
| `HeartbeatResult` / `SprintStepResult` / `BenchmarkResult` / `SignReleaseResult` / `RfcGatingResult` | heartbeat `cycle`, `system_latency_p95_ms: Option<f64>`, `telemetry`; step `status`, `progress_percent`, `advanced_tasks`; benchmark `holdout_benchmark_score`, `holdout_passed`; sign `signature`, `release_status`; gating `gating_passed`, `consensus_score`, `reason` |
| `RoomCoordination` | `ok: bool`, `room`, `project_id: Option<String>`, `agents: Vec<AgentActivity>`, `count`, `by_activity: BTreeMap<String, u64>`, `by_tone`, `claims: Vec<WorkClaim>`, `live_claim_count`, `conflicts: Vec<SoftConflict>`, `orphaned: Vec<WorkClaim>`, `direct_count: Option<u64>`, `effective_count` |
| `AgentActivity` | `bot_name`, `activity: ActivityState`, `detail`, `tone: ActivityTone`, `since: f64`, `run_id: Option<String>`, `claim_ids`, `held_paths`, `health: Option<String>`, `last_heartbeat_at: Option<f64>`, `attributed_by: Attribution`, `room_name: Option<String>`, `evidence: ActivityEvidence` |
| `ActivityEvidence` / `RunEvidence` | evidence `source: EvidenceSource`, `reason`, `detail`, `run: Option<RunEvidence>`, `last_heartbeat_at: Option<f64>`, `seconds_since_heartbeat: Option<f64>`; run `run_id`, `status: Option<String>`, `stop_reason: Option<String>`, `error: Option<String>`, `absent: bool` |
| `WorkClaim` | `claim_id`, `room_name`, `holder`, `kind: ClaimKind`, `subject`, `intent: ClaimIntent`, `project_id: Option<String>`, `run_id: Option<String>`, `detail`, `created_at: f64`, `renewed_at: f64`, `expires_at: Option<f64>`, `state: ClaimState`, `orphaned_at: Option<f64>`, `orphan_evidence: Option<serde_json::Value>`, `live: bool` |
| `SoftConflict` | `subject`, `kind`, `holders`, `claim_ids`, `reasons`, `states: BTreeMap<String, ActivityState>`, `reclaimable: bool`, `dead_holder: Option<String>`, `detail` |
| `ClaimInput` / `ReleaseReceipt` / `ReconcileResult` | input `holder`, `kind`, `subject`, `intent`, `detail`, `project_id`, `run_id`, `ttl_seconds`; release `released`, `by`, `owner_was`; reconcile `room`, `crashed`, `orphaned`, `announced` |
| Enums | `RunStatus` (`Pending`, `Running`, `Succeeded`, `Partial`, `Failed`, `Timeout`, `Cancelled`, `Unreadable { raw: Option<String> }`), `WarRoomLifecycle` (`Open`, `Closed`, `Unknown`), `Verification` (`ConsensusSupported`, `ConsensusDegraded`, `Tainted`, `Unverified`), `Taint` (`Clean`, `Suspect`, `Infected`, `Unscreened`), `WarRoomPolicy` (`Any`, `Majority`, `Supermajority`, `All`), `WarRoomStance` (`Supports`, `Opposes`, `Unsure`), `ActivityState` (`Working`, `Idle`, `Blocked`, `Unresponsive`, `Crashed`, `Offline`, `Unknown { raw: Option<String> }`), `ActivityTone`, `ClaimKind`, `ClaimIntent`, `ClaimState`, `EvidenceSource`, `Attribution` |

## Module layout

### `crates/ui-core/src/war_room/`

- `mod.rs` - re-exports only; `WarRoomConfig` validated against `UiConfig`.
- `config.rs` - `WarRoomConfig`, `PreviewConfig`, `CoordinationConfig`, `DeliberationConfig`, `CouncilConfig`, `WarRoomLayoutConfig`, `WarRoomError`; added to `UiConfig` as `war_room` at the owner.
- `enterprise_view.rs` - `WarRoomTabId`, `WAR_ROOM_TABS`, `TabProvenance`, `provenance_tone`, `WarRoomSectionKey`, `TAB_SECTION`, `EnterpriseCounts`, `tab_badge`, `section_error_title`, `section_empty_title`, `SectionData`, `section_has_data`, `telemetry_strip_provenance`, `SectionStatusView`, `section_status_view`.
- `enterprise_state.rs` - `EnterpriseState`, `SectionRead<T>` (projects into the shared `ui_core::read::ReadState<T>`; no second read-state enum), `EnterpriseAction`, `EnterpriseEffect`, `apply`: six independent reads, per-section retry, action error with its own retry, heartbeat refresh.
- `deliberation.rs` - `WarRoomLifecycle`, `lifecycle_from_state`, `RunTone`, `war_room_status_tone`, `policy_hint`, `stance_hint`, `contribution_problems`, `close_room_confirmation`, `unmet_stages`, `tainted_receipts`, `agreeing_members`, `dissent_entries`, `summarise_run`, `war_room_duration_text` (a guard over the shared `ui_core::time` duration formatter), `verification_tone`, `taint_tone`.
- `deliberation_state.rs` - `DeliberationState`, `DeliberationTab`, `RunRead`, `DetailRead`, `TranscriptRead`, `WriteBusy`, `DeliberationAction`, `DeliberationEffect`, `DeliberationStateError`, `apply`: generation-guarded detail reads, staged close, one write at a time, tab-scoped analytics/policy loads.
- `coordination.rs` - `activity_badge`, `health_badge`, `ReclaimAffordance`, `reclaim_affordance`, `RoomHeadline`, `room_headline`, `by_urgency`, `claims_by_subject`, `conflict_index`, `AssignmentDraft`, `empty_assignment_draft`, `AssignmentProblem`, `assignment_problems`, `assignment_warnings`, `assignment_receipt`, `ClaimExpiryView`, `claim_expiry_view`, `war_room_duration_label`, `LastReadView`, `last_read_view`, `ATTENTION_STATES`.
- `coordination_state.rs` - `CoordinationState`, `RoomDiscovery`, `CoordinationAction`, `CoordinationEffect`, `CoordinationStateError`, `apply`: bounded discovery ladder, manual retry, live polling, room switch reset, one busy verb, server-confirmed receipts.
- `council.rs` - `CouncilStrategy`, `COUNCIL_STRATEGIES`, `CouncilRequest`, `council_result_text`, `evaluate_result_text`; consumed by the Messages ActivityPanel, never duplicated there.

### `crates/ui-sections/src/war_room/`

- `mod.rs` - `war_room_view(&mut ScreenContext<'_>) -> SectionResponse`, `deliberation_view(...)`; registers `SectionId`s `warroom` and `deliberation` from navigation, never hardcoded.
- `shell.rs` - page header, six-tab bar, provenance chip, synthetic notice, action error with retry, per-section status line.
- `preview_telemetry.rs` - collapsed telemetry strip and its six preview cards.
- `coordination.rs` - room picker, member rows (activity + health), claims board, conflict rows, assignment form, release/reclaim/reconcile, live chip.
- `org_chart.rs`, `rfcs.rs`, `treasury.rs`, `missions.rs`, `council.rs` - the five preview tabs, each emitting `PreviewAction`.
- `deliberation/mod.rs` - tab host (`Runs`, `Analytics`, `Trigger Policy`).
- `deliberation/{runs,create_room,run_detail,stage_card,quorum_card,receipt_row,contribution,transcript}.rs` - the runs surface and its expandable evidence.
- `deliberation/{analytics,trigger}.rs` - stat tiles and distributions; policy card and read-only probe.

## TDD task list

Each task creates its files and tests first, runs `cargo test -p <crate> --test <suite>` to see it fail, implements, then reruns it. Fixtures live under `rust-frontend/tests/fixtures/`.

### Task 1: War Room wire models and recorded fixtures

**Files:** create `crates/ui-api/src/models/{war_room,enterprise,coordination}.rs`, `crates/ui-api/tests/war_room_models.rs`, fixtures `tests/fixtures/war_room/{index,run_atlas,transcript,analytics,trigger_policy,trigger_decision,enterprise_telemetry,enterprise_hierarchy,enterprise_rfcs,treasury,mission_pipeline,council_releases,coordination_atlas}.json`; modify `crates/ui-api/src/models.rs`, `lib.rs`.
**Interfaces:** every model in the three families above; `WarRoomModelError::UnknownVariant { field, value }`.
**Tests (exact):** `index_fixture_decodes_three_runs` - 3 rows, first `run_id == "run-1"`, `room == "war-room"`, `status == Running`; `stored_room_without_quorum_keeps_none` - `quorum == None`, first stage `status == "not reported"`, first receipt `taint == Unscreened` and `duration_ms == None`; `unreadable_status_keeps_raw_word` - `"state": "mystery"` -> `Unreadable { raw: Some("mystery") }`; `unknown_policy_keeps_raw_word` - `"quorum-ish"` -> `policy == "quorum-ish"`, `policy_parsed == None`; `transcript_gap_is_decoded_not_hidden` - `gap_free: false`, `count == 3`; `analytics_zero_rooms_keeps_count_zero` - duration all zero -> `count == 0`; `trigger_policy_decodes_all_thresholds` - `cooldown_seconds == 300`, `enabled == false`, 2 human-only strategies; `hierarchy_accepts_wrapped_and_unwrapped` - `{"data": {...}}` and plain both -> `sane == Some(true)`; `coordination_two_axes_decode_separately` - agent `activity: "blocked"`, `health: "healthy"` -> both preserved; `unknown_activity_word_is_preserved` - `"snoozing"` -> `Unknown { raw: Some("snoozing") }`; `claim_without_expiry_stays_none` - `expires_at: null` -> `None`.

### Task 2: Deliberation honesty model

**Files:** create `crates/ui-core/src/war_room/deliberation.rs`, `crates/ui-core/tests/war_room_deliberation.rs`; modify `crates/ui-core/src/war_room/mod.rs`, `config/ui.toml` (`[war_room.deliberation]`, `[war_room.copy]`).
**Interfaces:** `WarRoomLifecycle`, `lifecycle_from_state`, `RunTone`, `war_room_status_tone`, `policy_hint`, `stance_hint`, `contribution_problems`, `close_room_confirmation`, `unmet_stages`, `tainted_receipts`, `agreeing_members`, `dissent_entries`, `summarise_run`, `war_room_duration_text`, `verification_tone`, `taint_tone`.
**Tests (exact):** `lifecycle_maps_only_stored_states` - `"running"` Open, `"agreed"` Closed, `"mystery"` Unknown; `unknown_lifecycle_is_never_closed` - `"weird"` -> Unknown; `war_room_status_tone_maps_known_words` - `succeeded` Ok, `partial` Warn, `timeout` Bad, `pending` Idle; `policy_hint_knows_server_words` - `"any"` -> `Some`, `"quorum-ish"` -> `None`; `stance_hint_counts_only_supports` - supports contains `"toward quorum"`, opposes contains `"not toward"`; `author_limit_is_utf8_bytes` - 256 ASCII bytes -> no author problem, 130 × `é` (260 bytes) -> `"Author must contain 1 to 256 bytes."`; `body_limit_is_32_kib` - 32768 bytes ok, 32769 -> one body problem; `blank_author_and_body_are_refused` - both blank -> 2 problems; `summary_names_agree_required_dissent_isolation` - required 4, agreeing 2, dissenting 1, isolated 1, status `succeeded`, strategy `""` -> `"succeeded - 2/4 agreed, 1 dissenting, 1 isolated (fixed 3-stage)"`; `summary_without_quorum_says_no_quorum` - no stage quorum, final None, `running`, strategy `majority` -> `"running - no quorum recorded (majority)"`; `summary_unreadable_names_error` - `Unreadable`, error `"boom"` -> `"unreadable record: boom"`; `war_room_duration_text_guards_non_finite` - NaN and -5 -> the not-reported sentence; 61_000 -> `"1m 01s"` (unit templates come from the shared `ui-core::time` formatter, which owns them); `unmet_stages_skip_missing_quorum` - passed, failed, none -> `["round_2"]`; `tainted_receipts_cross_stages` - 1 + 2 -> 3; `agreeing_members_dedupe_and_sort` - `[zed, amy]` + `[amy]` -> `["amy", "zed"]`; `dissent_entries_flatten_verbatim` - `{round_1: {amy: "no"}}` -> one entry `(round_1, amy, "no")`; `verification_vocabulary_has_no_verified` - exactly 4 labels and none equals `"verified"`.

### Task 3: Enterprise preview view derivations

**Files:** create `crates/ui-core/src/war_room/enterprise_view.rs`, `crates/ui-core/tests/war_room_enterprise.rs`; modify `config/ui.toml` (`[war_room.preview]`), `config/copy.toml` (`war_room.preview.*`).
**Interfaces:** `WarRoomTabId`, `WarRoomTab`, `WAR_ROOM_TABS`, `TabProvenance`, `provenance_tone`, `WarRoomSectionKey`, `TAB_SECTION`, `EnterpriseCounts`, `tab_badge`, `section_error_title`, `section_empty_title`, `SectionData`, `section_has_data`, `telemetry_strip_provenance`, `SectionStatusView`, `section_status_view`.
**Tests (exact):** `six_tabs_in_old_order` - ids `coordination, org_chart, rfcs, treasury, missions, council`; `coordination_is_the_only_tab_without_a_read` - exactly one `None` in `TAB_SECTION`; `provenance_tones_differ` - measured is the blue tone, preview the attention tone, labels `"measured"` and `"preview"`; `badge_uses_server_count_only` - `{departments_count: 4, active_rfcs_count: null}` -> org_chart `Some("4")`, rfcs `None`; `badge_ignores_arrived_rows` - counts None with 3 RFC rows -> `None`; `non_finite_badge_is_none` - NaN -> `None`; `hierarchy_needs_one_roster_row` - empty object false, chiefs 1 true, csuite 1 true, departments 1 true; `empty_list_is_not_data` - rfcs `[]` false, rfcs 1 true, treasury Some true, treasury None false; `error_and_empty_titles_are_distinct` - for all 6 keys both copy values exist and differ; `strip_provenance_discloses_preview` - present contains `"preview evidence only"`, absent contains `"has not been read"`; `status_view_failed_with_last_data_warns_stale` - error + has_data -> `Stale`, never `Error`; `status_view_failed_without_data_is_error` - `Error { title, reason }`; `status_view_loading_then_empty` - loading -> `Loading`, otherwise `Empty`.

### Task 4: Coordination model derivations

**Files:** create `crates/ui-core/src/war_room/coordination.rs`, `crates/ui-core/tests/war_room_coordination.rs`; modify `config/ui.toml` (`[war_room.coordination]`).
**Interfaces:** `activity_badge`, `health_badge`, `ReclaimAffordance`, `reclaim_affordance`, `RoomHeadline`, `room_headline`, `by_urgency`, `claims_by_subject`, `conflict_index`, `AssignmentDraft`, `empty_assignment_draft`, `AssignmentProblem`, `assignment_problems`, `assignment_warnings`, `assignment_receipt`, `ClaimExpiryView`, `claim_expiry_view`, `war_room_duration_label`, `LastReadView`, `last_read_view`, `ATTENTION_STATES`.
**Tests (exact):** `unknown_activity_is_not_measured` - `Unknown` -> `"Not measured"`, gray; `absent_health_is_unknown_not_healthy` - `None` -> `"Health unknown"`/gray, `"healthy"` -> green, `"dead"` -> red; `reclaim_requires_orphan_or_reclaimable_conflict` - live active claim, no conflict -> `false` with `"holder has not crashed"`; orphaned -> true; reclaimable conflict containing the id -> true; `headline_leads_with_effective_count` - 6 effective, 3 direct -> `"6 bots"`, `"3 direct · 3 inherited or rule-matched"`; 6/6 -> `"all members are direct"`; direct None -> `"resolved through the effective roster"`; 1 -> `"1 bot"`; `urgency_puts_crashed_first` - `[idle z, crashed b, blocked a]` -> `[b, a, z]`, tie by name; `subject_groups_largest_first_then_name` - s2(2), s1(1) -> s2 then s1; `assignment_problems_name_each_field` - blank draft -> fields `["holder", "subject"]`; ttl 0 -> `ttl_seconds`; 65-char holder -> `holder`; 501-char detail -> `detail`; bad kind/intent -> both named; `ttl_bounds_are_one_to_3600` - 0 problem, 1 ok, 3600 ok, 3601 problem; `assignment_warning_only_for_unknown_holder` - roster `[amy]`, holder `bob` -> 1 warning, `amy` -> 0, empty roster -> 0; `receipt_states_lease_length_not_countdown` - live, created 100, expires 700, now 200 -> contains `"10m lease"` and not `"expires in"`; `receipt_non_live_says_nobody_holds_it` - live false -> contains its state; `expiry_view_prefers_not_reported` - `None` -> `"expiry not reported"`; remaining 20 -> amber `"expires in 20s"`; remaining 100 -> green; expired 65 past -> gray `"expired 1m 5s ago"`; `duration_rounds_once_without_carry` - 599.7 -> `"10m"`, 3599.7 -> `"1h"`, 7199.7 -> `"2h"`, 59.7 -> `"1m"`, 0.5 -> `"<1s"`; `last_read_is_stale_after_two_polls` - None -> `"no read yet"` stale; 9_999 ms -> fresh; 10_000 ms -> stale.

### Task 5: Deliberation state reducer

**Files:** create `crates/ui-core/src/war_room/deliberation_state.rs`, `crates/ui-core/tests/war_room_deliberation_state.rs`.
**Interfaces:** `DeliberationState`, `DeliberationTab`, `RunRead`, `DetailRead`, `TranscriptRead`, `WriteBusy`, `DeliberationAction`, `DeliberationEffect`, `DeliberationStateError`, `apply`.
**Tests (exact):** `open_b_supersedes_slow_a` - Open(A), Open(B), DetailLoaded(A) -> detail stays B's loading, no A payload; `detail_failure_is_not_empty` - DetailFailed(B, `"timeout"`) -> `Failed("timeout")`; `transcript_failure_keeps_run` - DetailLoaded(B) then TranscriptFailed(B, `"403"`) -> detail B remains, transcript `Failed`; `create_selects_server_record` - CreateSucceeded(run-9) -> selected run-9, list contains it once; `contribution_clears_body_only_on_accept` - refused -> body kept, accepted -> body `""` and author kept; `second_write_while_busy_is_refused` - busy `Contribute`, then Close -> no effect, busy unchanged; `close_is_staged_until_confirmed` - RequestClose -> pending true, no Close effect; ConfirmClose -> one Close effect; `tab_count_is_null_while_unread` - loading None, failed None, loaded 3 -> `Some(3)`; `analytics_and_policy_load_on_first_visit_only` - first visit one FetchAnalytics, second while Loaded none; `selection_survives_tab_switch` - select B, go Analytics, back -> B.

### Task 6: Coordination state reducer

**Files:** create `crates/ui-core/src/war_room/coordination_state.rs`, `crates/ui-core/tests/war_room_coordination_state.rs`.
**Interfaces:** `CoordinationState`, `RoomDiscovery`, `CoordinationAction`, `CoordinationEffect`, `CoordinationStateError`, `apply`.
**Tests (exact):** `discovery_ladder_is_bounded` - configured 2 delays, 3 failures -> `GiveUp` with the last reason and Retry offered; `manual_retry_restarts_ladder` - after GiveUp, Retry -> first delay again; `failed_poll_keeps_last_board` - snapshot Some, PollFailed -> snapshot unchanged, poll error Some, `last_read` unchanged; `successful_poll_advances_last_read` - PollSucceeded(1000) -> `Some(1000)`; `switching_room_resets_board_and_age` - room A loaded, Select(B) -> snapshot None, `last_read` None; `refused_assignment_keeps_draft` - AssignFailed(`"422"`) -> draft unchanged, error shown; `receipt_is_built_from_response` - AssignSucceeded(claim) -> receipt from claim, not the draft; `one_busy_verb_at_a_time` - Busy(Release), then Reclaim -> no effect; `live_off_emits_no_poll` - ToggleLive(false) -> no Poll effect, true -> exactly one.

### Task 7: Shared council strategy model

**Files:** create `crates/ui-core/src/war_room/council.rs`, `crates/ui-core/tests/war_room_council.rs`; create `crates/ui-api/src/war_room/council.rs`, `crates/ui-api/tests/council_client.rs`; modify `crates/ui-api/src/war_room/mod.rs`.
**Interfaces:** `CouncilStrategy`, `COUNCIL_STRATEGIES`, `CouncilRequest`, `council_result_text`, `evaluate_result_text`; `ui_api::war_room::council::{CouncilClient, run_council, evaluate_question}`.
**Tests (exact):** `strategy_words_match_server` - `["auto", "single", "ensemble", "council", "debate"]`; `result_prefers_final_answer` - `{final_answer: "A", verdict: "B"}` -> `"A"`; `result_falls_back_in_order` - only `decision` and `summary` -> `decision` value; `result_truncates_to_6000` - 7,000-char answer -> 6,000 chars; `unrecognised_shape_is_capped_json` - one unknown key -> contains `"key"` and length `<= 6000`; `evaluate_truncates_to_4000` - 5,000 -> 4,000; `rounds_default_from_config` - `[war_room.council] max_rounds` 3.

### Task 8: War Room shell and preview telemetry

**Files:** create `crates/ui-sections/src/war_room/{mod,shell,preview_telemetry}.rs`, `crates/ui-sections/tests/war_room_shell.rs`; modify `crates/ui-sections/src/lib.rs`, `config/ui.toml` navigation (add `warroom`, `deliberation`), `config/copy.toml` (`war_room.shell.*`).
**Interfaces:** `war_room_view(&mut ScreenContext<'_>) -> SectionResponse`, `deliberation_view(...)`, `preview_telemetry`.
**Tests (exact, `AppHarness` from `ui-verify`):** `registers_both_navigation_ids` - registry resolves `warroom` and `deliberation`; `coordination_is_the_default_tab` - first open tab is `Live Coordination`; `preview_telemetry_starts_collapsed` - `"show preview"` present, six StatCard labels absent; `preview_toggle_expands_once` - click -> six cards with telemetry, click again -> hidden; `preview_without_payload_says_so` - telemetry None -> one sentence, no cards; `provenance_chip_matches_open_tab` - coordination `"measured"`, treasury `"preview"`; `synthetic_notice_is_on_every_tab` - all six tabs contain the disclaimer; `failed_read_names_its_own_tab` - treasury failed while rfcs loaded -> treasury error, rfcs list still rendered; `last_good_data_survives_failed_reread` - notice contains `"may be out of date"` and rows remain; `action_retry_repeats_the_action` - heartbeat failed -> Try again -> second Heartbeat effect, no full reload; `tab_badge_hidden_without_server_count` - telemetry None -> no numeric badges.

### Task 9: Enterprise preview tabs

**Files:** create `crates/ui-sections/src/war_room/{org_chart,rfcs,treasury,missions,council}.rs`, `crates/ui-sections/tests/war_room_preview_tabs.rs`.
**Interfaces:** `org_chart_tab`, `rfcs_tab`, `treasury_tab`, `missions_tab`, `council_tab`, each `(&mut Ui, &TokenSet, &CopyCatalog, &PreviewData) -> PreviewAction`.
**Tests (exact):** `org_chart_renders_chiefs_and_optional_tree` - 1 chief + 1 department -> `"C-Suite Roster (1)"` and department panel; sane badge `"hierarchy sane"`; `org_chart_absent_hierarchy_is_empty_not_blank` - None, no error -> empty title; with error -> error title, never both; `rfc_list_selects_first_when_none_selected` - first row active; `rfc_detail_shows_review_and_debate_counts` - 2 reviews, 3 arguments -> `"(2)"` and `"(3)"`; `rfc_consensus_dash_when_not_finite` - NaN -> `"—"`; `new_rfc_requires_title_and_body` - title only -> submit disabled, both -> enabled; `treasury_percent_clamps_and_guards_zero` - spent 200 / allocated 100 -> `100`, allocated 0 -> `0`; `treasury_reset_only_for_tripped_breaker` - nominal dept -> no button; tripped -> button; `sprint_step_is_scoped_to_one_sprint` - busy sprint B -> A enabled, B disabled; `council_sign_follows_signature` - CTO role present -> `SIGNED`, no button; absent -> button; `council_promotion_stays_disabled` - `multi_sig_verified` -> `"Promotion unavailable"`, disabled; `council_benchmark_only_when_unsigned` - SWE absent -> button, present -> score badge.

### Task 10: Deliberation runs, detail and evidence

**Files:** create `crates/ui-sections/src/war_room/deliberation/{mod,runs,create_room,run_detail,stage_card,quorum_card,receipt_row,contribution,transcript}.rs`, `crates/ui-sections/tests/war_room_deliberation.rs`; modify `config/copy.toml` (`war_room.deliberation.*`).
**Interfaces:** `deliberation_runs_view`, `runs_list`, `create_room_form`, `run_detail`, `stage_card`, `quorum_card`, `receipt_row`, `contribution_form`, `transcript_panel`, `DeliberationViewAction`.
**Tests (exact):** `failed_index_read_is_not_an_empty_list` - error -> reason node, no `"No war room runs yet"`; `index_empty_state_names_how_to_open` - empty -> hint names the create form and the tool; `run_row_hides_legacy_strategy` - `legacy_fixed` absent, `majority` present; `tainted_row_is_labelled` - `"tainted"` marker; `unknown_lifecycle_hides_write_controls` - `"lifecycle unknown"` sentence, no contribution form; `closed_room_keeps_transcript_and_hides_form` - transcript rows remain; `open_room_shows_contribution_form`; `unmet_stages_are_listed` - `"quorum not met at: round_2"`; `tainted_receipts_banner_precedes_stages` - banner before first stage card; `minority_dissent_is_verbatim` - exact preserved text; `stage_expands_to_quorum_and_receipts` - collapsed -> no quorum; click -> tally `2/4` and receipt rows; `quorum_card_flags_engine_disagreement` - false -> `"ENGINE DISAGREES WITH POLICY"`; `transcript_gap_is_loud` - `gap_free false` -> `"SEQUENCE GAP DETECTED"`; `transcript_failure_is_unknown_not_absent` - contains `"unknown rather than absent"`.

### Task 11: Deliberation analytics and trigger policy

**Files:** create `crates/ui-sections/src/war_room/deliberation/{analytics,trigger}.rs`, `crates/ui-sections/tests/war_room_analytics.rs`.
**Interfaces:** `analytics_panel`, `trigger_panel`, `decision_card`, `duration_tile`, `distribution`.
**Tests (exact):** `duration_tile_zero_rooms_is_not_measured` - count 0 -> `"not measured"`; `duration_tile_formats_p95_and_count` - count 2, p50 0.5, p95 1.5 -> `"1.5s"`, sub starts `"p50 500ms · 2 closed rooms"`; `duration_tile_singular_room` - count 1 -> `"1 closed room"`; `distribution_sorts_desc` - `{a: 1, b: 3}` -> `b` first; `distribution_empty_says_no_runs`; `policy_card_renders_every_threshold` - 6 tiles including `"300s"` cooldown and `"2"` rooms per turn; `probe_evaluate_disabled_on_blank` - `"   "` -> disabled; `decision_card_shows_gate_and_roster` - open_room true -> `"would open"`, gate, roster joined; `policy_failed_read_offers_retry`.

### Task 12: Live coordination panel

**Files:** create `crates/ui-sections/src/war_room/coordination.rs`, `crates/ui-sections/tests/war_room_coordination_view.rs`; modify `config/copy.toml` (`war_room.coordination.*`).
**Interfaces:** `coordination_panel(&mut Ui, &TokenSet, &CopyCatalog, &mut CoordinationState, &CoordinationData) -> CoordinationAction`.
**Tests (exact):** `no_rooms_read_is_error_with_retry` - rooms error -> error + Retry, never a no-rooms claim; `server_says_no_rooms_is_empty` - empty list, no error -> empty state; `draft_rooms_are_filtered_and_disclosed` - 1 draft of 3 -> 2 selectable, caption names the hidden draft; `member_row_shows_activity_and_health` - `Working` + `Healthy` badges both present; `crashed_holder_offers_reclaim` - reclaim enabled; `unresponsive_holder_does_not` - disabled with its reason; `reconcile_and_reclaim_are_separate_buttons` - both present, distinct labels; `failed_snapshot_is_not_an_empty_board` - error -> no `"no agents"` claim; `live_chip_keeps_age_after_failed_poll` - text unchanged from the last success, stale tone; `assignment_form_blocks_on_bounds` - ttl 0 -> bound problem and submit disabled; `assignment_receipt_quotes_server_claim` - server holder/subject in receipt; `expiry_countdown_ticks_between_polls` - now +1s -> label one second shorter; `conflict_without_claim_row_is_shown_explicitly` - conflict with no matching claim -> its own row.

### Task 13: Snapshots, diagnostics and agent stories

**Files:** create `crates/ui-sections/tests/war_room_snapshots.rs`, `rust-frontend/tests/scripts/{war_room_tabs_flow,deliberation_room_flow,coordination_reclaim_flow}.json`.
**Interfaces:** `AppHarness`, `SnapshotStore` from `ui-verify`; `phoenix-ui-verify --script`.
**Tests (exact):** `war_room_snapshot_matrix_has_no_diagnostics` - every combination below yields empty `diagnose` for every configured code; `war_room_story_switches_tabs_without_losing_errors` - treasury error persists when returning to treasury; `deliberation_story_opens_room_and_contributes` - create -> selected, contribute -> body clears once; `coordination_story_reclaims_only_crashed` - only the crashed row enables Reclaim, click -> exactly one Reclaim effect.

## Snapshot matrix

- Themes: `phoenix-dark`, `phoenix-light` (`config/themes/*.toml`).
- Scales (`pixels_per_point`): `1.0`, `1.5`, `2.0`.
- Viewports: `1400x900` (default window), `1024x768` (narrow), `760x600` (below the 768 boundary).
- Each row is two combinations (one per theme), 9 rows = 18 core combinations:

| Viewport | Scale | Themes | Suffix |
|---|---|---|---|
| 1400x900 | 1.0 | dark, light | `s100_1400x900` |
| 1400x900 | 1.5 | dark, light | `s150_1400x900` |
| 1400x900 | 2.0 | dark, light | `s200_1400x900` |
| 1024x768 | 1.0 | dark, light | `s100_1024x768` |
| 1024x768 | 1.5 | dark, light | `s150_1024x768` |
| 1024x768 | 2.0 | dark, light | `s200_1024x768` |
| 760x600 | 1.0 | dark, light | `s100_760x600` |
| 760x600 | 1.5 | dark, light | `s150_760x600` |
| 760x600 | 2.0 | dark, light | `s200_760x600` |

- **Tier A, all 18 combinations (54 PNGs):** `war_room_coordination`, `war_room_preview`, `deliberation_runs`.
- **Tier B, dark+light at 1.0/1400x900 only (16 PNGs):** `war_room_rfcs`, `war_room_treasury`, `war_room_telemetry_open`, `deliberation_detail`, `deliberation_analytics`, `deliberation_trigger`, `coordination_assignment`, `coordination_conflict`.
- Naming: the shared `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`; here `<subsystem>` is `war_room` and `<state>` is `{screen}` (for example `war_room/phoenix-dark_1.5_1024x768_preview.png`). The `s{scale}_{viewport}` suffixes in the table above are the `<scale>_<viewport>` components.
- Policy: threshold `0.6`, max failed pixels `0` from `[verification]`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **70 golden PNGs**.

## Acceptance criteria

- `cargo test --workspace` in `rust-frontend/` exits 0 with every War Room test counted (a filter matching nothing is a failure, not a pass).
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` exits 0 with no diagnostics from any configured code.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings in `ui-sections/src` or `ui-app/src`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No new `unsafe`, `#[allow]`/`#[expect]`, `unwrap`/`expect`/`panic!`, and no suppressed diagnostics.
- All 70 snapshots reviewed against the matrix; no unreviewed `.new.png` remains.

## Soft-coding table

| Value | Owner | Consumer |
|---|---|---|
| War-room routes (index, run, transcript, analytics, trigger policy, evaluate, create, contributions, close), enterprise routes (17), coordination routes (snapshot, tree, claim create/release/reclaim, reconcile), council routes (run, evaluate) | `[api.routes]` in `ui.toml` as templates, never literals | `ui-api` clients |
| Room discovery ladder `[2000, 4000, 8000, 16000, 32000, 64000]`, live poll `5000`, stale factor `2`, clock tick `1000` | `[war_room.coordination]` | `coordination.rs`, `coordination_state.rs` |
| Claim TTL default `120`, min `1`, max `3600`; holder `64`, subject `2000`, detail `500`; activity urgency order; attention states | `[war_room.coordination]` | assignment mirror, `by_urgency` |
| Contribution author bytes `256`, body KiB `32`; council max rounds `3`, result slice `6000`, evaluate slice `4000`; transcript stage heights | `[war_room.deliberation]`, `[war_room.council]`, `[war_room.layout]` | `deliberation.rs`, `council.rs`, views |
| Tab ids, order, labels, provenance labels/hints, section keys, error/empty title keys, strip sentences | `[war_room.preview]` + `config/copy.toml war_room.preview.*` | `enterprise_view.rs` |
| Quorum policy hints, stance hints, lifecycle words, taint/verification labels, summary format, duration unit templates | `config/copy.toml war_room.deliberation.*` | `deliberation.rs` |
| Every header, tab, badge, button, tooltip, empty/error sentence, receipt, warning | `config/copy.toml war_room.*` | `CopyCatalog::get` in views |
| Colors, spacing, radius, typography, motion, activity/health/taint/provenance tones | `config/themes/*.toml` via `TokenSet` (extend `ui-design` tokens, never inline) | every War Room view |
| Layout breakpoints, column widths, transcript and synthesis max heights | `[war_room.layout]` + tokens | `shell.rs`, `run_detail.rs`, `coordination.rs` |
| Snapshot dir, script dir, fixture dir, diagnostic codes, threshold, max failed pixels | `[verification]` (existing) | `ui-verify` |

## Foundation integration points

- `UiConfig` - adds `WarRoomConfig` under `[war_room]` at the owner (`ui-core::config`), never a second config file; the navigation entries `warroom` and `deliberation` are added to `[navigation] entries` in `config/ui.toml`.
- `TokenSet` - every visual value; new semantic tones (provenance, activity, health, taint, ledger bars) are added to `ui-design::tokens` and both theme TOMLs, never inline.
- `CopyCatalog` - every string; a missing key surfaces as `CopyError::Missing { key }`, never a silent default.
- `ScreenContext` - both views receive `&mut ScreenContext<'_>` and borrow `ui`, `tokens`, `copy`, `state`, `limits`; it is never stored.
- `AppHarness` - the kittest wrapper from `ui-verify` (`AppHarness::from_config`, `from_parts(config, tokens, copy, state, reader)`; raw `egui_kittest::Harness` keeps its own name) drives flows, diagnostics and snapshots; no bespoke harness.
- `ApiClient` - the only HTTP boundary; `ui-sections` holds no reqwest, no route string and no JSON envelope handling.
- `SectionId`/`SectionRegistry` - `warroom` and `deliberation` are registered from navigation config, not hardcoded.
- `AppState` - `DeliberationState` and `CoordinationState` live there; panels receive them through `ScreenContext` and emit typed actions.
- `GroupTreeNode` - the coordination room picker reuses the group tree model owned by the Team Ops plan (`ui-core::workforce`); this plan defines no second tree.
- Tool/subagent timing and duration text consume `ui-core::time` (owned by the Swarm plan); the War Room adds no second formatter.
- No War Room module redefines any of these; extensions happen at the named owner and keep the foundation names.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan registers its configured view ids.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
