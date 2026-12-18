# Workflows and Forge Subsystem Plan

## 1. Header

**Goal:** Port the Workflows workspace (workflow definitions, dynamic graph routes, runs and events, goal contracts and missions, checkpoints and background jobs) and the Forge workspace (skill workshop, evolution, approval policy, benchmarks) to the egui workspace at `rust-frontend/`, keeping every old behavior - including its honest "unknown is not empty" failure states - without copying old code.

**Architecture:** `ui-api` owns the wire models, route templates and clients for both gateway surfaces; `ui-core` owns the pure domain (status vocabulary, run merge, stamp formatting, approval gating, goal/mission transitions, checkpoint/job validation, workshop/evolution/policy/benchmark rules, reducers); `ui-sections/src/workflows/` renders the Workflows and Forge sections with `ui-design` primitives through `ScreenContext`. No view holds a color, size, string, tab list, route, timeout or row cap.

**Tech Stack:** Rust 1.99.1, egui/eframe 0.38, egui_kittest 0.38 (flows and snapshots), egui_extras 0.38, serde + toml, reqwest + tokio through `ApiClient`, `time` (UTC stamp formatting).

**Spec:** `frontend/src/components/sections/WorkflowsSection.tsx`, `ForgeSection.tsx`, `WorkflowRunInspector.tsx`; `frontend/src/lib/workflows.ts`, `goals.ts`, `workshop.ts`, `evolution.ts`, `policy.ts`, `benchmarks.ts`; foundation plan `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` (Global Constraints, File Structure, Soft-Coding Policy, Task 12 row 5).

**Global Constraints:** `frontend/` is read-only reference; soft coding only; Rust 1.99.1; no `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`; tests return `Result`; no embedded database; every Cargo command runs with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`; no commits unless the operator authorizes them.

**Review Focus:**
1. **Unknown versus empty** - the old page keeps a failed run list, durability read, suite read and results read visibly failed with retry; the port must never render a failed read as an empty list or a zero count.
2. **Run identity and merge** - persisted rows arrive as `id`/`state`/`plan_version` while legacy rows use `run_id`/`status`/`graph_version`; merging must neither collapse distinct runs nor overwrite a loaded run with a thinner list row, and a detail failure must keep known runs listed.
3. **Approval and control safety** - approve/reject is available only for `waiting_approval`; a rejection must send `decision: "rejected"` (the old client once recorded every rejection as an approval); suspend/resume/signal/compensate show only what the route returned.
4. **Capability honesty** - several routes are partial: replan records a durable request, dynamic execute only stores a definition, perceive only counts, simulate is a projection, and executors can be unbound; the UI must never present a request or projection as executed work.
5. **Bounded, legible growth** - long event logs, durable logs, job stdout, ledger events and proposals are capped and virtualized; DPI/theme changes must not clip status badges, graph rows or long error text.

## 2. Old-Reference Inventory

- `WorkflowsSection.tsx` - page shell: 6 domain tabs, refresh, register action, notice timer (6000 ms), `statusTone` vocabulary, epoch/ISO stamping, honest JSON parsing.
- `WorkflowsSection.tsx` `WorkflowsPanel` - definitions list, graph inspect, plan history, register form, hydrate, durability, dynamic perceive/execute, runs list merged with session runs, active-run actions, approval controls, events/durable/replay/projection, turn counting.
- `WorkflowsSection.tsx` `GoalsPanel` - goal contracts, plan drafts, attempt transitions, missions, mission thread attach, integrity audit.
- `WorkflowsSection.tsx` `OpsPanel` - checkpoints (create, diff, rollback confirm) and background jobs (submit, filter, logs, cancel).
- `WorkflowRunInspector.tsx` - run report, history timeline, executor readiness, suspend/resume, signal, sweep waits, fork, simulate.
- `ForgeSection.tsx` - page shell: 4 domain tabs, refresh, notice timer (8000 ms), `BasisChips` (basis/evidence_kind disclosure).
- `ForgeSection.tsx` `WorkshopPanel` - proposals list, evaluate, promote (explicit approval), rollback confirm, authoring (distill/publish/propose).
- `ForgeSection.tsx` `EvolutionPanel` - identity, update state, update check, candidate propose/benchmark/gate/rollback, ledger.
- `ForgeSection.tsx` `PolicyPanel` - policy list, action evaluation, add/remove policy, approvals list, create/decide approval.
- `ForgeSection.tsx` `BenchmarksPanel` - suite list, run suite, run report, recorded results, per-source error separation.
- `lib/workflows.ts` - 40 routes for definitions, runs, approvals, replan/compensate, dynamic, turns, events/durable/replay, durability, hydrate, project, plans, patch, checkpoints, jobs; every normalizer keeps absent values absent.
- `lib/goals.ts` - contract, plan, attempt and mission routes; mission records accept `body`-nested and flattened shapes; transition targets are the server literals.
- `lib/workshop.ts` - proposal records with `status`/`state` alias, evidence refs, evaluation, moderation; distill/publish/propose/evaluate/promote/rollback routes.
- `lib/evolution.ts` - identity, persisted update state (booleans only when strictly true), ledger, update check/request/skip/recover, candidate propose/benchmark/gate/rollback, `canApplyUpdate`.
- `lib/policy.ts` - policy rules, decisions and approvals; `created_at` normalizes ISO or epoch seconds/millis and stays `null` for unreadable values (never 1970).
- `lib/benchmarks.ts` - suites, recorded case results, run reports; all read routes have separate failure states.
- `lib/http.ts` (indirect) - `errMsg` distinction between 401 (session), 403 (permission) and 404 (gone) that banners replace with typed errors.
- `lib/use-notice.ts` (indirect) - one owned notice timer; a second notice restarts the delay instead of being extinguished early.
- `lib/time.ts` (indirect) - `stampOr` honesty rule: unreadable time stays unreadable unless the caller asks for raw.
- `components/ui`, `components/patterns`, `ConfirmDialog` (indirect) - tabs, badges, state boundaries, empty states, confirmation dialogs the page composes.

## 3. Typed API Models (`ui-api`)

`ui_api::workflows::models` (all `Debug, Clone, PartialEq`, serde with documented aliases, no synthesized values):
- `WorkflowListItem { id, name, version, description: Option<String>, node_count: u32 }`
- `WorkflowGraphNode { id, kind: String, executor: Option<String>, requires_approval: bool, status: Option<String>, prompt: Option<String> }`
- `WorkflowGraph { version: u32, nodes: BTreeMap<String, WorkflowGraphNode>, edges: Vec<serde_json::Value>, metadata: BTreeMap<String, serde_json::Value> }`
- `WorkflowDefinition { id, name, version, description, graph: WorkflowGraph, variables, policies }`
- `WorkflowRun { run_id, workflow_id, graph_version: u32, status, state, node_states: BTreeMap<String, String>, active_nodes, completed_nodes, failed_nodes, waiting_nodes, iteration_counts: BTreeMap<String, u32>, metrics, history: Vec<Value>, waiting_reason: Option<String>, approval_request_id: Option<String>, created_at, updated_at }`
- `WorkflowRunListItem { run_id, workflow_id, status, graph_version, active_nodes, completed_nodes, failed_nodes, waiting_nodes, waiting_reason, created_at, updated_at }`
- `RunHistory { run_id, count: u32, events: Vec<RunHistoryEntry> }`, `RunHistoryEntry { index: u32, event_id, event_type, timestamp, idempotency_key: Option<String>, node_id: Option<String>, reason: Option<String> }`
- `RunReport { run_id, workflow_id, state, nodes_completed: u32, results: BTreeMap<String, Value>, error: Option<String> }`
- `SimulationResult { workflow_id, run_id, status, waves: u32, nodes_visited, node_outcomes, state_keys, simulated: bool, execution_label, notes }`
- `ExecutorListing { bound, count: u32, domain_executors, domain_bound, domain_bindings_complete: Option<bool>, public_dynamic_default_executor: Option<String>, domain_binding_policy: Option<DomainBindingPolicy>, note }`
- `ExecutorReadiness::{Unknown, Legacy, Unbound, Projection, PartiallyHostBound, AllHostBound}`
- `ReplanResult { request_id, run_id, state, detail, record: Option<Value>, status, new_graph_version: u32, patch_operations, run: Option<WorkflowRun>, reason: Option<String>, resume_error: Option<String> }`
- `CompensationResult { run_id, compensated: u32, nodes }`, `TurnOutcome { run_id, turns: u32 }`
- `WorkflowEvent { event_id, workflow_run_id, event_type, timestamp, payload }`, `RunEvents { run_id, events, count }`, `DurableRunEvents { run_id, count, events, corrupt_tail }`
- `ReplayReport { run_id, replayable: bool, events: u32, history: Vec<ReplayEvent> }`, `ReplayEvent { seq: u32, event_id, event_type, node_id: Option<String>, message: Option<String>, created_at }`
- `DurabilityStatus { dispatcher: DispatcherStatus, store: StoreStatus }`
- `PlanHistory { workflow_id, versions: Vec<u32>, count: u32, latest_source: Option<String> }`, `PlanRecord { workflow_id, version: u32, source, created_at }`
- `DynamicPerceiveResult { observed: u32, proposal: Option<Value> }`, `DynamicExecuteResult { workflow_id, name, description: Option<String>, graph: Option<Value>, executor, state, owner_id: Option<String>, created_at, updated_at: Option<String> }`
- `Checkpoint { checkpoint_id, label, created_at: i64, root_path, files_count: u32, test_passed: Option<bool>, failure_count: u32, git_ref: Option<String> }`, `CheckpointCreateResult`, `RollbackResult`, `CheckpointDiff`
- `JobRecord { job_id, status, exit_code: Option<i32>, stdout, stderr, execution_seconds: Option<f64>, artifacts, error: Option<String>, started_at: Option<i64>, completed_at: Option<i64>, metadata, title: Option<String> }`, `JobLogs`
- `GoalContract { id, owner_id, created_at: i64, updated_at: i64, objective, status }`, `PlanVersion { id, owner_id, created_at, updated_at, contract_id, version: u32, content, status }`, `TaskAttempt { id, owner_id, created_at, updated_at, plan_id, intent, status }`
- `Mission { mission_id, owner, objective, constraints, budget, status, thread_ids, artifacts, created_at, updated_at }`
- `IntegrityFlaggedTask { task, reason }`, `IntegrityReport { flagged: Vec<IntegrityFlaggedTask> }`
- `WorkflowsModelError::{MissingField { path }, Shape { path, detail }}` - normalizer errors only; transport failures stay `ApiError` from the foundation

`ui_api::workflows::forge_models`:
- `SkillEvolutionProposal { id, skill_name, candidate_version, candidate_md: Option<String>, base_version: Option<String>, status, evidence: Vec<WorkshopEvidence>, evaluation: Option<WorkshopEvaluation>, moderation: Option<WorkshopModeration>, notes, reject_reason: Option<String>, created_by: Option<String>, created_at: Option<String>, updated_at: Option<String>, history }`
- `WorkshopEvidence { reference: String }`, `WorkshopEvaluation { ran_at, error, validation_kind, checks_total, checks_passed, score: Option<f64>, findings, suite }`, `WorkshopModeration { status, model: Option<String>, reason }`
- `EvolutionLedgerEvent { event, candidate_id: Option<String>, at: Option<i64>, reason: Option<String> }`
- `EvolutionIdentity { agent_id, alpha_version, git_commit, git_commit_source, git_commit_note, os, architecture, runtime, release_channel, update_state, capabilities, identity_version: Option<u32>, created_at: Option<String> }`
- `EvolutionUpdateState { state: UpdateState, checked_at, installed_version, latest_tag, error, available_version, can_apply: bool, reason, can_self_update: bool, deployment_mode, skipped_versions, mutation_started: bool, state_corrupt: bool, transaction_id, backup_ref, current_commit, target_commit, source, failed_attempts: u32, last_applied_at, last_successful_at }` - `UpdateState` is consumed from the Settings plan (`ui-api`), the one shared update-state enum; this struct adds only evolution-specific fields.
- `PolicyRule { policy_id, action_pattern, actor, project_id, auto, note, created_at: Option<String> }`, `PolicyDecision { verdict, reason, matched_rule: Option<String> }`, `ForgeApprovalRequest { request_id, action, actor, project_id, reason, status, decided_by: Option<String>, created_at: Option<String> }`
- `BenchmarkSuite { name, version, cases: u32 }`, `BenchmarkCaseResult { result_id, suite, case_id, passed: bool, score: f64, detail, duration_sec: f64, created_at: i64 }`, `BenchmarkRunReport { suite, version, total: u32, passed: u32, failed: u32, results }`

## 4. Module Layout

`rust-frontend/crates/ui-core/src/workflows/`:
- `mod.rs` - re-exports, `WorkflowsState`, `ForgeState`.
- `status.rs` - `StatusTone`, `workflow_status_tone`, `node_tone`, `policy_tone`, `executor_readiness`.
- `stamp.rs` - `fmt_epoch_utc`, `fmt_iso_or_raw`, `RunCounts`, `format_counts`.
- `run_merge.rs` - `RunMap`, `merge_persisted_runs`, `run_ids`, `run_label`.
- `detail.rs` - `RunDetail`, `RunAction`, `available_actions`, `approval_controls`, `ApprovalBody`.
- `goals.rs` - `ContractDraft`, `AttemptStatus`, `attempt_statuses`, `mission_targets`, `parse_plan_content`, `MissionCard`.
- `ops.rs` - `CheckpointDraft`, `JobDraft`, `JobValidation`, `job_filter_options`, `clamp_list_limit`.
- `forge/mod.rs` - re-exports.
- `forge/workshop.rs` - `ProposalRow`, `proposal_status`, `evidence_refs`, `score_percent`, `validate_distill`, `validate_publish`.
- `forge/evolution.rs` - `UpdateReadout`, `can_apply_update`, `validate_gate`, `GateOutcome`.
- `forge/policy.rs` - `PolicyRow`, `to_iso_or_none`, `auto_tone`, `approval_actions`, `validate_policy`.
- `forge/benchmarks.rs` - `SuiteRow`, `ResultRow`, `ReportSummary`, `summarize_report`.
- `state.rs` - `WorkflowsEvent`, `WorkflowsEffect`, `ForgeEvent`, `apply_workflows`, `apply_forge`.

`rust-frontend/crates/ui-api/src/workflows/`: `mod.rs`, `models.rs`, `forge_models.rs`, `routes.rs` (`WorkflowsRoutes`, `ForgeRoutes` composed from configured bases), `client.rs` (`WorkflowsClient`, `ForgeClient` over `ApiClient`).

`rust-frontend/crates/ui-sections/src/workflows/`:
- `mod.rs` - `workflows_section`, `forge_section`, `SectionId` registration.
- `page.rs` - header, configured tabs, refresh, notice.
- `definitions.rs` - definitions, inspect graph, plan history, register.
- `dynamic.rs` - perceive/execute blocks.
- `runs.rs` - runs list, active run, events/durable/replay/projection, turns.
- `inspector.rs` - run report, history, executors, controls, simulate.
- `goals.rs` - contracts, plans, attempts, missions, integrity.
- `ops.rs` - checkpoints and jobs.
- `shared.rs` - `Block`, `StatusBadge`, `ErrorBanner`, `JsonField`.
- `forge/mod.rs`, `forge/workshop.rs`, `forge/evolution.rs`, `forge/policy.rs`, `forge/benchmarks.rs`.

## 5. TDD Task List

**Task 1 - Workflow definition and run models.**
Files: `tests/fixtures/api/workflows_list.json`, `workflow_definition.json`, `workflow_run.json`, `workflow_run_legacy.json`, `workflow_run_empty.json`, `workflow_runs_list.json`; `ui-api/src/workflows/models.rs`; `ui-api/tests/workflows_models.rs`.
Interfaces: produces `WorkflowListItem`, `WorkflowGraph`, `WorkflowGraphNode`, `WorkflowDefinition`, `WorkflowRun`, `WorkflowRunListItem`.
Tests: `workflow_list_parses_envelope` (len `2`, first id `wf-alpha`, version `3`, node_count `4`, second description `None`); `definition_graph_counts` (version `2`, nodes `2`, edges `1`); `definition_node_flags` (`n2` requires approval, `n1` executor `model`, `n2` prompt `None`); `run_normalizes_rust_aliases` (`run_id` `wfr-7`, status `running`, graph_version `2`, node_states len `3`, `n2` `failed`, active `["n3"]`); `run_legacy_aliases_parse` (graph_version `5`, iteration `n1` `3`, history len `1`); `run_empty_is_unknown_not_error` (status `unknown`, graph_version `1`, active empty); `run_list_parses_mixed_shapes` (len `2`, ids `wfr-7`, `wfr-8`, second status `completed`).

**Task 2 - Run detail and observability models.**
Files: `tests/fixtures/workflows/api/run_events.json` (namespaced; the run inspector owns `run_inspector/api/run_events.json`), `durable_events.json`, `replay_report.json`, `run_report.json`, `executors.json`, `executors_legacy.json`, `simulation.json`, `plan_history.json`; `ui-api/tests/workflows_detail_models.rs`.
Interfaces: produces `RunHistory`, `RunReport`, `WorkflowEvent`, `RunEvents`, `DurableRunEvents`, `ReplayReport`, `ExecutorListing`, `SimulationResult`, `PlanHistory`.
Tests: `events_normalize_legacy_names` (len `2`, first id `ev-1`, kind `node.completed`); `durable_events_keep_corrupt_tail` (count `3`, corrupt_tail len `1`); `replay_report_lists_history` (replayable `true`, events `3`, history len `2`, first seq `1`); `report_results_parse_map` (nodes_completed `2`, results len `2`, error `None`); `executor_listing_parses_domain_bindings` (bound len `2`, completeness `Some(false)`); `executor_legacy_listing_has_no_completeness` (bound len `1`, completeness `None`); `simulation_is_labelled_dry_run` (waves `3`, simulated `true`, execution_label `dry_run_simulation`); `plan_history_versions_sorted` (`[1,2,3]`, latest_source `Some("manual")`).

**Task 3 - Goals, missions, checkpoints and jobs models.**
Files: `tests/fixtures/api/goals_contracts.json`, `goals_plans.json`, `goals_attempts.json`, `missions.json`, `missions_legacy.json`, `integrity_report.json`, `checkpoints.json`, `jobs.json`, `job_logs.json`; `ui-api/tests/workflows_ops_models.rs`.
Interfaces: produces `GoalContract`, `PlanVersion`, `TaskAttempt`, `Mission`, `IntegrityReport`, `Checkpoint`, `JobRecord`, `JobLogs`.
Tests: `goal_contract_parses_epoch_fields` (id `gc-1`, objective `Ship the plan`, created_at `1797552000`); `plan_version_keeps_content_map` (version `1`, content `steps` len `2`); `attempt_status_parses` (status `running`); `mission_reads_body_shape` (mission_id `m-1`, status `active`, thread_ids len `2`, artifacts len `1`); `mission_reads_flattened_shape` (mission_id `m-2`); `integrity_report_lists_flags` (flagged len `1`, task `verify migrations`); `checkpoint_null_test_state_stays_unknown` (test_passed `None`, git_ref `Some("abc123")`, files_count `12`); `job_metadata_title_surfaces` (title `Some("Build docs")`, exit_code `Some(0)`); `job_genuine_nulls_stay_none` (second job exit_code `None`, started_at `None`); `job_logs_expose_stdout_verbatim` (stdout `ok\n`, stderr empty).

**Task 4 - Forge models.**
Files: `tests/fixtures/api/forge_proposals.json`, `forge_proposal_alt.json`, `evolution_identity.json`, `evolution_update_state.json`, `evolution_ledger.json`, `policy_rules.json`, `policy_approvals.json`, `policy_decision.json`, `benchmark_suites.json`, `benchmark_results.json`, `benchmark_run_report.json`; `ui-api/src/workflows/forge_models.rs`; `ui-api/tests/forge_models.rs`.
Interfaces: produces `SkillEvolutionProposal`, `WorkshopEvidence`, `WorkshopEvaluation`, `WorkshopModeration`, `EvolutionIdentity`, `EvolutionUpdateState`, `EvolutionLedgerEvent`, `PolicyRule`, `PolicyDecision`, `ForgeApprovalRequest`, `BenchmarkSuite`, `BenchmarkCaseResult`, `BenchmarkRunReport`.
Tests: `proposal_state_alias_becomes_status` (status `proposed`, id `prop-1`, evidence len `1`, ref `run-4`); `proposal_alt_names_parse` (id `prop-2`, skill_name `translate`); `proposal_evaluation_score_parses` (score `Some(0.75)`, validation_kind `Some("structural-only")`); `identity_missing_fields_are_unknown` (agentId `phoenix`, capabilities len `2`, omitted `os` is `unknown`); `update_can_apply_only_when_true` (fixture canApply `false`, missing canApply `false`); `update_state_keeps_skipped_versions` (len `1`, failed_attempts `2`); `ledger_event_alias_from_type` (len `2`, second event `candidate.gated`); `policy_created_at_epoch_becomes_iso` (`1797552000` -> `2026-12-18T00:00:00Z`); `policy_created_at_invalid_is_none` (never epoch `0`); `policy_alt_field_names_parse` (policy_id `pol-2`, auto `deny`); `approval_absent_created_at_stays_none`; `decision_matched_rule_optional` (`Some("pol-1")`); `benchmark_suite_cases_parse` (cases `3`); `benchmark_result_failed_flag` (first passed `true`, score `0.9`); `benchmark_report_counts` (total `3`, passed `2`, failed `1`, results len `2`).

**Task 5 - Routes and clients over `ApiClient`.**
Files: `ui-api/src/workflows/routes.rs`, `client.rs`; `ui-api/tests/workflows_client.rs`.
Interfaces: consumes `ApiClient` and `[api.workflows]`/`[api.forge]`; produces `WorkflowsRoutes`, `ForgeRoutes`, `WorkflowsClient` (definitions, runs, approvals, replan, compensate, dynamic, turns, events, durable, replay, durability, hydrate, project, plans, patch, checkpoints, jobs), `ForgeClient` (workshop, evolution, policy, benchmarks, goals, missions).
Tests: `workflows_base_comes_from_config` (base `/workflows`); `run_route_encodes_run_id` (`wfr/7` -> `/workflows/runs/wfr%2F7`); `approval_route_encodes_node` (`n 1` -> `n%201`); `start_run_body_omits_absent_plan_version` (body has no `plan_version` key); `reject_posts_rejected_decision` (`decision` `rejected`, `approved` `false`); `list_jobs_always_sends_limit` (`/jobs?limit=50`); `server_error_maps_to_status_variant` (500 -> `ApiError::Status` with `StatusCode::INTERNAL_SERVER_ERROR`); `session_expired_is_not_permission_denied` (401 and 403 map to distinct copy keys).

**Task 6 - Status vocabulary and stamps.**
Files: `ui-core/src/workflows/status.rs`, `stamp.rs`; `ui-core/tests/workflows_status.rs`.
Interfaces: produces `StatusTone`, `workflow_status_tone`, `node_tone`, `policy_tone`, `fmt_epoch_utc`, `fmt_iso_or_raw`, `RunCounts`, `format_counts`.
Tests: `workflow_status_tone_maps_documented_statuses` (completed Success, running Info, waiting_approval Warning, failed Danger, cancelled Neutral, `frobnicated` Neutral); `node_tone_maps_inspector_statuses` (succeeded Success, ready Info, waiting Warning, aborted Danger); `auto_policy_tone_maps_verdicts` (allow Success, approval Warning, deny Danger); `fmt_epoch_utc_is_deterministic` (`1797552000` -> `2026-12-18T00:00:00Z`); `fmt_epoch_zero_is_absent` (`None`, view renders the copy key); `fmt_iso_invalid_returns_raw` (`yesterday` -> `yesterday`); `counts_line_reads_completed_failed_waiting_total` (`1`, `1`, `0`, `3`).

**Task 7 - Run merge and active-run detail.**
Files: `ui-core/src/workflows/run_merge.rs`, `detail.rs`; `ui-core/tests/workflows_run_state.rs`.
Interfaces: consumes `WorkflowRun`, `WorkflowRunListItem`; produces `RunMap`, `merge_persisted_runs`, `run_ids`, `run_label`, `RunDetail`, `available_actions`, `approval_controls`, `ApprovalBody`.
Tests: `merge_keeps_loaded_run_over_list_row` (existing status `running` survives list row `completed`); `merge_adds_unknown_list_run` (`wfr-8` inserted, node_states empty); `merge_keeps_session_only_runs` (len `2` with `wfr-session`); `run_ids_are_sorted` (`["wfr-7","wfr-8"]`); `run_label_includes_status` (`wfr-7 · running`), `run_label_without_run_is_id` (`wfr-9`); `approval_controls_require_waiting_approval` (visible only for `waiting_approval` with waiting nodes); `reject_sends_rejected_decision`; `signal_allowed_only_waiting_event`; `suspend_hidden_when_suspended`.

**Task 8 - Goals and missions domain.**
Files: `ui-core/src/workflows/goals.rs`; `ui-core/tests/workflows_goals.rs`.
Interfaces: produces `ContractDraft`, `AttemptStatus`, `attempt_statuses`, `mission_targets`, `parse_plan_content`, `MissionCard`.
Tests: `create_contract_requires_objective` (`workflows.error.objective_required`); `plan_content_must_be_json_object` (`[]` -> `workflows.error.plan_json_object`); `plan_content_parse_error_names_input` (message contains `Plan content`); `attempt_statuses_are_server_literals` (`["pending","running","succeeded","failed","cancelled"]`); `mission_targets_exclude_draft` (`["active","paused","completed","cancelled"]`); `mission_card_reads_both_shapes` (body -> `m-1`, flattened -> `m-2`).

**Task 9 - Checkpoints and jobs domain.**
Files: `ui-core/src/workflows/ops.rs`; `ui-core/tests/workflows_ops.rs`.
Interfaces: produces `CheckpointDraft`, `JobDraft`, `JobValidation`, `job_filter_options`, `clamp_list_limit`.
Tests: `checkpoint_label_required` (`workflows.error.checkpoint_label`); `checkpoint_root_defaults_to_dot` (`"."`); `job_command_required` (`workflows.error.job_command`); `job_timeout_must_be_positive` (`0` -> `workflows.error.timeout_positive`); `job_filter_options_include_all_and_known` (`["","queued","running","completed","failed","cancelled","timed_out"]`); `clamp_list_limit_bounds` (`500` -> `100`, `0` -> `1`, `50` -> `50`); `null_exit_code_stays_absent` (`0` -> `Some(0)`, null -> `None`).

**Task 10 - Forge workshop and evolution domain.**
Files: `ui-core/src/workflows/forge/workshop.rs`, `evolution.rs`; `ui-core/tests/forge_workshop.rs`.
Interfaces: produces `ProposalRow`, `proposal_status`, `evidence_refs`, `score_percent`, `validate_distill`, `validate_publish`, `UpdateReadout`, `can_apply_update`, `validate_gate`, `GateOutcome`.
Tests: `proposal_status_prefers_status_over_state` (`proposed`, alt `promoted`); `evidence_refs_keep_order` (`["run-4","run-5"]`); `score_percent_rounds` (`0.75` -> `75%`, absent -> copy key); `distill_requires_one_source` (whitespace only -> `forge.error.sources_required`); `publish_requires_name_and_title` (`forge.error.name_required`, `forge.error.title_required`); `moderation_absent_is_not_approved` (no badge, never `approved`); `can_apply_requires_explicit_true` (missing -> `false`); `update_readout_names_reason` (`benchmark gate not met`); `gate_requires_candidate_and_baseline_json` (`forge.error.candidate_required`); `gate_outcome_renders_reason`.

**Task 11 - Forge policy and benchmarks domain.**
Files: `ui-core/src/workflows/forge/policy.rs`, `benchmarks.rs`; `ui-core/tests/forge_policy.rs`.
Interfaces: produces `PolicyRow`, `to_iso_or_none`, `auto_tone`, `approval_actions`, `validate_policy`, `SuiteRow`, `ResultRow`, `ReportSummary`, `summarize_report`.
Tests: `epoch_seconds_becomes_iso` (`1797552000` -> `2026-12-18T00:00:00Z`); `epoch_millis_becomes_iso` (`1797552000000` -> same); `invalid_created_at_is_none` (`not a date` -> `None`, never `1970`); `auto_tone_maps_verdicts` (allow Success, approval Warning, deny Danger); `approval_actions_only_when_pending` (pending -> approve+reject, approved -> none); `policy_add_requires_pattern` (`forge.error.pattern_required`); `report_summary_renders_passed_of_total` (`2/3 passed`, failed `1`); `suite_row_shows_cases` (`3 cases`); `failed_result_gets_danger_tone`; `read_failure_is_not_empty` (error `Some` -> unavailable copy, not empty state).

**Task 12 - Workflows page shell, definitions and dynamic views.**
Files: `ui-sections/src/workflows/mod.rs`, `page.rs`, `definitions.rs`, `dynamic.rs`, `shared.rs`; `ui-sections/tests/workflows_page.rs`.
Interfaces: consumes `ScreenContext`, `WorkflowsState`, primitives; produces `workflows_section`, `forge_section`, `Block`, `StatusBadge`, `ErrorBanner`.
Tests: `workflows_page_renders_six_tabs_from_config` (exact labels `Workflows`, `Dynamic graph`, `Runs & events`, `Goals`, `Missions`, `Checkpoints & jobs`); `forge_page_renders_four_tabs_from_config` (`Skill Workshop`, `Evolution`, `Policy`, `Benchmarks`); `refresh_reloads_every_panel` (fetch count `2`); `notice_clears_after_configured_delay` (present at `5999` ms, gone at `6000`); `definitions_empty_state_uses_copy` (`workflows.empty.definitions`); `definitions_badge_counts_rows` (`2 definition(s)`); `inspect_toggles_graph_for_same_id` (node rows shown, second click hides); `start_run_opens_runs_tab` (active tab `Runs & events`, selected `wfr-7`); `register_requires_name` (`workflows.error.name_required`).

**Task 13 - Runs view and run inspector.**
Files: `ui-sections/src/workflows/runs.rs`, `inspector.rs`; `ui-sections/tests/workflows_runs.rs`.
Interfaces: consumes `RunMap`, `RunDetail`, `WorkflowRunInspector` models; produces `runs_panel`, `run_inspector`.
Tests: `runs_list_failure_is_not_empty` (error banner copy, retry present, empty state absent); `known_runs_survive_list_failure` (tab `wfr-7` still listed); `active_run_shows_counts` (`1 completed`, `1 failed`, `0 waiting`, `3 nodes total`); `approval_approve_clears_waiting` (waiting_nodes empty, status `running`); `approval_reject_reports_rejected` (decision `rejected` sent); `events_render_capped_rows` (fixture `250` rows, rendered `workflows.event_rows` = `200`); `durable_corrupt_tail_is_visible` (`1 corrupt record`); `replay_reports_not_claimed_as_match` (no match/mismatch verdict); `projection_is_labelled_written`; `turn_count_renders_turns` (`5 turn(s)`).

**Task 14 - Goals, missions and operations views.**
Files: `ui-sections/src/workflows/goals.rs`, `ops.rs`; `ui-sections/tests/workflows_goals_ops.rs`.
Interfaces: consumes `GoalsState`, `OpsState`; produces `goals_panel`, `missions_panel`, `ops_panel`.
Tests: `goal_create_requires_objective` (error copy); `plan_save_appends_version` (versions `[1]` then `[1,2]`); `attempt_transition_sends_server_literal` (`succeeded`); `mission_transition_offers_four_targets` (draft excluded); `integrity_audit_renders_flags` (`verify migrations`); `mission_attach_requires_thread_id` (`workflows.error.thread_required`); `checkpoint_create_requires_label`; `checkpoint_rollback_needs_confirm` (dialog title `Roll back checkpoint cp-1?`); `job_submit_sends_timeout` (`300`); `job_status_filter_reloads` (request `?status=completed&limit=50`); `job_logs_render_capped_lines`; `job_cancel_updates_status` (`cancelled`).

**Task 15 - Forge views.**
Files: `ui-sections/src/workflows/forge/mod.rs`, `workshop.rs`, `evolution.rs`, `policy.rs`, `benchmarks.rs`; `tests/fixtures/api/evolution_update_state_checked.json`; `ui-sections/tests/forge_views.rs`.
Interfaces: consumes `ForgeState`; produces `forge_section`, `workshop_panel`, `evolution_panel`, `policy_panel`, `benchmarks_panel`.
Tests: `workshop_promote_requires_confirm` (title `Promote proposal prop-1?`; confirm sends `approve: true`); `workshop_rollback_is_destructive` (confirm label `Roll back`); `workshop_authoring_requires_title` (`forge.error.title_required`); `evolution_update_unavailable_shows_reason` (`benchmark gate not met`); `evolution_check_updates_state` (state becomes `UP_TO_DATE`); `policy_add_appends_row` (`pol-3`); `policy_evaluate_shows_verdict` (`approval`); `policy_approval_decide_updates_row` (`approved`); `benchmarks_run_updates_report` (`2/3 passed`); `benchmarks_results_failure_is_not_empty` (unavailable copy present).

**Task 16 - Verification stories and snapshot matrix.**
Files: `ui-verify/tests/workflows_stories.rs`; snapshot manifest under `rust-frontend/tests/snapshots/workflows/manifest.json` (never under `tests/fixtures/screens/`, which holds known-bad UI fixtures for diagnostics).
Interfaces: consumes `AppHarness`, `SnapshotStore`.
Tests: `verify_story_workflows_definitions_clean` (`--diagnose` no diagnostics); `verify_story_workflows_runs_clean`; `verify_story_forge_policy_clean`; `workflow_snapshot_matrix_matches_configured_cases` (all `20` names exist and match).

## 6. Snapshot Matrix

Viewports come from `UiConfig`: `1400x900` = `window.width/height`, `960x600` = `window.min_width/min_height`. Scales are `1x` (1.0), `1.5x` (1.5), `2x` (2.0) pixels-per-point. Themes are `phoenix-dark` and `phoenix-light`. Every name is composed as `<subsystem>/<theme>_<scale>_<viewport>_<state>` via `[verification] snapshot_name_template`; the flat labels below are `<state>` aliases (e.g. `workflows_definitions_dark_1x_1400x900` -> `workflows/phoenix-dark_1.0_1400x900_definitions`). All 20 exact cases:

- `workflows_definitions_dark_1x_1400x900`, `workflows_definitions_light_1x_1400x900`, `workflows_definitions_dark_1_5x_1400x900`, `workflows_definitions_light_1_5x_1400x900`, `workflows_definitions_dark_2x_1400x900`, `workflows_definitions_light_2x_1400x900`
- `workflows_definitions_dark_1x_960x600`, `workflows_definitions_light_1x_960x600`, `workflows_definitions_dark_1_5x_960x600`, `workflows_definitions_light_1_5x_960x600`, `workflows_definitions_dark_2x_960x600`, `workflows_definitions_light_2x_960x600`
- `workflows_run_detail_dark_1x_1400x900`, `workflows_run_detail_light_1x_1400x900`
- `workflows_empty_dark_1x_1400x900`, `workflows_empty_light_1x_1400x900`
- `forge_workshop_dark_1x_1400x900`, `forge_workshop_light_1x_1400x900`
- `forge_policy_dark_1x_960x600`, `forge_benchmarks_light_1x_960x600`

Definitions snapshots load `workflows_list.json` + `workflow_definition.json`; run detail loads `workflow_run.json` + `run_events.json`; Forge loads `forge_proposals.json`, `policy_rules.json` and `benchmark_suites.json` respectively.

## 7. Acceptance Criteria

- `cargo test --workspace` is green with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`; every filter used by a task matches its asserted test count (a filter matching nothing is a failure).
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` exit `0`; every touched feature configuration still compiles.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` reports no diagnostics; all 20 snapshots reviewed against the matrix.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports zero findings for the new `ui-sections` code; every retained literal is structural or allowlisted with a comment.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- Every `workflows.*` and `forge.*` copy key referenced by code exists in `config/copy.toml` with a non-empty value; every token referenced exists in both themes.
- Every configured route, tab list, notice delay and row cap is consumed by code (a config key with no consumer fails the config test).
- No new `unsafe`, `allow`/`expect`, `unwrap`/`expect`/`panic!` occurrences in new code; the subsystem does not raise the repository ratchet counts.
- When commits are not authorized, stop after verification and report the outstanding checks.

## 8. Soft-Coding Table

| Value | Owner file | Key |
|---|---|---|
| Forge navigation entry | `config/ui.toml` | `navigation.entries` (`forge`) |
| Workflows/Forge tab ids and order | `config/ui.toml` | `workflows.tabs`, `forge.tabs` |
| Notice lifetimes | `config/ui.toml` | `workflows.notice_ms` (`6000`), `forge.notice_ms` (`8000`) |
| Event, durable, replay row caps | `config/ui.toml` | `workflows.event_rows`, `durable_rows`, `replay_rows` |
| Plan history and diff caps | `config/ui.toml` | `workflows.plan_versions`, `checkpoint_diff_rows` |
| Job list and log caps | `config/ui.toml` | `workflows.job_rows` (`50`), `job_rows_max` (`100`), `job_log_lines`, `job_default_timeout_seconds` (`300`) |
| Job filter and priority options | `config/ui.toml` | `workflows.job_status_filter`, `job_priority_options` |
| Forge row caps | `config/ui.toml` | `forge.proposal_rows`, `ledger_rows`, `benchmark_result_rows`, `approval_rows` |
| Workflows route base | `config/ui.toml` | `api.workflows.base` |
| Forge route bases | `config/ui.toml` | `api.forge.workshop_base`, `evolution_base`, `policy_base`, `benchmarks_base` |
| Goals, missions, checkpoints, jobs routes | `config/ui.toml` | `api.workflows.goals_base`, `missions_path`, `checkpoints_path`, `jobs_path` |
| Tab labels, block titles, badges, empty states, errors, confirmations, status words | `config/copy.toml` | `workflows.*`, `forge.*` |
| Status badge colors, graph node colors, code block surface, spacing, radius, type | `config/themes/*.toml` | `workflows.*`, `forge.*` token groups via `TokenSet` |

## 9. Foundation Integration Points

- `UiConfig` - consumes `[workflows]`, `[forge]`, `[api.workflows]`, `[api.forge]`, `window`, `limits` and `verification`; it never re-parses TOML or holds its own defaults.
- `TokenSet` - reads the `workflows` and `forge` token groups plus the base color, spacing, radius, type and motion scales; no literal color or size appears in `ui-sections`.
- `CopyCatalog` - every user-visible string is fetched by key; a missing key becomes a typed error banner, never a silent default.
- `ScreenContext` - `workflows_section(ctx)` and `forge_section(ctx)` use `ctx.ui`, `ctx.tokens`, `ctx.copy`, `ctx.state`, `ctx.limits`; `AppState` carries `WorkflowsState` and `ForgeState`, and `SectionRegistry` maps `SectionId("workflows")` and `SectionId("forge")`.
- `AppHarness` - kittest flows, `SnapshotStore` for the matrix and `phoenix-ui-verify` stories; `ui-sections` never instantiates `egui_kittest` directly (raw `egui_kittest::Harness` keeps its own name).
- `ApiClient` - `WorkflowsClient` and `ForgeClient` are built from it; `ui-sections` never calls `reqwest` directly.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan owns `workflows` and `forge`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
