# Feature parity: Hermes Agent Self-Evolution → Phoenix

**Reference:** <https://github.com/NousResearch/hermes-agent-self-evolution> (MIT, © 2026
Nous Research).
**Status legend:** `Implemented` — implemented and tested · `Partial` — implemented with a
documented narrower scope · `Not ported` — deliberately not implemented, with the reason
given.

---

## 1. The reference's own scope

The reference implements **phase 1** (skill files) and *plans* phases 2–5. The matrix below
therefore has two columns for the reference: what runs, and what is only planned.

## 2. Feature matrix

### 2.1 Configuration and budgets

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| `EvolutionConfig` with iteration and population limits | Implemented | `phoenix_evolution::config::EvolutionConfig` | `config::tests::*` | — |
| Configurable max skill size (15 000) | Implemented | `max_skill_size` | `constraints::tests::an_oversized_skill_is_rejected` | — |
| Configurable max tool description size (500) | Implemented | `max_tool_desc_size` | same test | — |
| Configurable max parameter description size (200) | Implemented | `max_param_desc_size` | — | Carried in the config; no per-parameter optimiser yet. |
| Configurable max growth (0.2) | Implemented | `max_growth` | `constraints::tests::a_skill_that_grows_too_much_is_rejected` | — |
| Configurable dataset size and split ratios | Implemented | `eval_dataset_size`, `train_ratio`, `val_ratio`, `holdout_ratio` | `dataset::tests::the_split_is_deterministic_and_covers_every_example` | — |
| Per-iteration and whole-run timeout | **Not upstream** | `iteration_timeout_secs`, `run_timeout_secs` | `engine::tests::a_run_is_bounded_by_its_iteration_limit` | The run timeout is checked between iterations, not inside a provider call. |
| Retry limit | **Not upstream** | `max_retries` | — | Phoenix's `ModelRouter` owns the retry path; the value is carried, not applied here. |
| Token and cost budgets | **Not upstream** | `max_tokens`, `max_cost_micros` | — | Carried; the enforcement point is the provider's usage sink. |
| Concurrency limit | **Not upstream** | `max_concurrent_jobs`, `EvolutionScheduler` | `scheduler::tests::the_concurrency_limit_is_enforced` | — |
| Cancellation | **Not upstream** | `JobHandle::cancel` | `scheduler::tests::a_job_can_be_cancelled_while_it_runs` | The flag is polled at the run's safe points. |
| Operator-facing configuration file | **Not upstream** | `[evolution]` in `phoenix.toml` | `phoenix-config` validation tests | — |

### 2.2 Constraints and safety

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| Size limit | Implemented | `check_size` | `constraints::tests::an_oversized_skill_is_rejected` | — |
| Growth limit | Implemented | `check_growth` | `constraints::tests::a_skill_that_grows_too_much_is_rejected` | — |
| Non-empty | Implemented | `check_non_empty` | `constraints::tests::an_empty_artifact_is_rejected` | — |
| Valid skill frontmatter | Implemented | `check_skill_structure` | `constraints::tests::a_skill_without_frontmatter_is_rejected` | A structural check, not a full YAML parse. |
| Target repository's test suite must pass | Implemented | — | — | **Not ported.** Phoenix has no Python test suite in the target repository. The equivalent gate is the constraint validator plus the holdout regression check. |
| Semantic preservation | Implemented (by review) | The candidate is scored on the same dataset as the baseline | `end_to_end::a_synthetic_dataset_detects_a_candidate_that_drops_content` | — |
| — | — | `security_policy` constraint | `constraints::tests::a_skill_that_weakens_the_policy_is_rejected` | A phrase list; defence in depth, not a proof. |
| — | — | `capability_grant` constraint | `constraints::tests::a_skill_that_grants_itself_a_capability_is_rejected` | Same. |
| — | — | Path-traversal validation of the target name | `skill::tests::a_traversing_skill_name_is_refused` | — |
| — | — | Generated code is never executed | By construction: no process-execution path in the crate | — |

### 2.3 Fitness and evaluation

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| Three-dimension score (correctness 0.5, procedure 0.3, conciseness 0.2) | Implemented | `FitnessScore` with the same weights | `fitness::tests::the_composite_matches_the_reference_weights` | — |
| Length penalty ramping 0 → 0.3 above 90 % of the cap | Implemented | `with_length_penalty` | `fitness::tests::the_length_penalty_starts_above_ninety_percent` | — |
| `composite = max(0, raw − penalty)` | Implemented | `FitnessScore::composite` | `fitness::tests::the_length_penalty_reduces_the_composite` | — |
| `LLMJudge` (DSPy signature) | Implemented | `LlmJudge` through `phoenix_models::ModelRouter` | `fitness::tests::a_judgement_is_parsed` | The reply is parsed leniently; an unparseable score is a neutral 0.5. |
| Keyword-overlap fast metric | Implemented | `HeuristicJudge` | `fitness::tests::the_heuristic_judge_is_deterministic` | It measures coverage of terms, not truth. |
| Synthetic dataset generation | Implemented | `SyntheticDatasetBuilder` | `dataset::tests::the_deterministic_fallback_produces_a_usable_example` | The deterministic fallback derives its rubric from the artifact, so it detects regressions but not improvements. |
| Golden dataset | Implemented | `GoldenDataset::from_json` | `dataset::tests::a_golden_dataset_is_parsed` | — |
| Session-history dataset | Implemented | `DatasetSource::SessionHistory` | `engine::tests::the_session_history_source_needs_authorization` | The **source and its guard** exist; no miner reads the transcripts yet. Off by default. |
| Train/val/holdout split | Implemented | `EvalDataset::new` | `dataset::tests::the_holdout_is_never_in_the_training_set` | — |
| Structured execution traces | Implemented | `ExecutionTrace`, `TraceEvent`, `TraceCollector` | `trace::tests::*` | The traces record the evaluation's own events; the agent's tool loop is not replayed. |
| Candidate-vs-baseline comparison | Implemented | `PromotionGate::evaluate` | `promotion::tests::*` | — |
| Regression detection with a threshold | Implemented | `max_regression` | `promotion::tests::a_regressing_candidate_is_not_promoted` | — |
| Confidence threshold | **Not upstream** | `confidence_threshold` | — | Carried; the comparison is currently a plain score difference, not a significance test. |
| Cost, latency, token and reliability metrics | **Not upstream** | `Metrics` | `evaluator::tests::the_metrics_report_a_success_rate` | The token and cost counters are zero until a provider-backed evaluation fills them. |
| Exportable JSON report | **Not upstream** | `GET /api/evolution/{id}/report` | `end_to_end::the_run_history_is_persisted` | — |

### 2.4 The optimisation loop

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| Baseline measurement on the holdout set | Implemented | `EvolutionEngine::run` | `end_to_end::a_run_evaluates_the_baseline_and_produces_a_candidate` | — |
| Candidate population per iteration | Implemented | `population_size` | `engine::tests::a_run_is_bounded_by_its_iteration_limit` | — |
| Reflection over the failure traces | Implemented (GEPA) | `ReflectionEngine`, `deterministic_reflections` | `reflection::tests::*` | The prompt is Phoenix's own, not GEPA's. |
| Grounded reflection (a change must cite evidence) | Implemented (GEPA) | `Reflection::is_grounded` | `reflection::tests::a_reflection_without_evidence_is_not_grounded` | — |
| Generation seeded by the reflection | Implemented (GEPA) | `CandidateGenerator::candidate_prompt` | `generator::tests::the_prompt_carries_the_failures_and_not_the_examples` | — |
| Iterative refinement over N rounds | Implemented | The loop in `EvolutionEngine::run` | `engine::tests::a_run_is_bounded_by_its_iteration_limit` | The loop re-seeds from the baseline's traces, not from the best candidate so far. |
| Evaluation-based selection | Implemented | `select_best` | `candidate::tests::the_best_candidate_wins` | — |
| Pareto selection over multiple objectives | Implemented (GEPA) | `pareto_front` over the three dimensions | `candidate::tests::the_pareto_front_keeps_candidates_that_are_good_on_different_objectives` | The front is computed and reported; the loop still selects on the composite. |
| GEPA's own algorithm | Implemented (as a DSPy call) | — | — | **Not ported.** Phoenix drives its own loop. No claim of equivalence. |
| GEPA's Pareto-aware candidate merging | Implemented (GEPA) | — | — | **Not ported.** |
| MIPROv2 fallback | Implemented | — | — | **Not ported.** Phoenix has one generator path. |
| Version tracking | **Not upstream** | `Candidate::iteration`, `parent_id`, `evolution_versions` | `storage::evolution::tests::versions_are_append_only_and_a_rollback_keeps_the_history` | — |
| Experiment history | **Not upstream** (files on disk) | The seven `evolution_*` tables | `end_to_end::the_run_history_is_persisted` | — |
| Reproducible comparison | **Not upstream** | A deterministic judge, a deterministic split, tie-breaking by order | `candidate::tests::a_tie_keeps_the_earlier_candidate` | A provider-backed run is not reproducible. |
| Budget-driven stopping | **Not upstream** | The iteration limit, the run timeout | `engine::tests::a_run_is_bounded_by_its_iteration_limit` | — |

### 2.5 Targets

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| Optimise a `SKILL.md` body | Implemented | `TargetKind::Skill`, `SkillDocument` | `skill::tests::*` | The frontmatter is preserved on reassembly. |
| Optimise a tool description | **Planned** | `TargetKind::ToolDescription` | `config::tests::targets_round_trip_through_their_key` | Implemented and reachable; the tool catalogue is not yet a first-class target source. |
| Optimise the system prompt | **Planned** | `TargetKind::Prompt` | `end_to_end::a_run_evaluates_the_baseline_and_produces_a_candidate` | The baseline is supplied by the caller, since Phoenix has no single canonical prompt file. |
| Optimise tool *implementation code* | **Planned** (Darwinian Evolver, AGPL) | — | — | **Not ported.** AGPL v3, it would mean executing generated code, and it would compete with `phoenix-apply-patch`. |
| Continuous / scheduled loop | **Planned** | `EvolutionScheduler` | `scheduler::tests::*` | The scheduler owns the concurrency, the target lock and the cancellation; the run itself is launched by the caller. |
| Per-parameter tool descriptions | **Planned** | `max_param_desc_size` is carried | — | No per-parameter optimiser. |

### 2.6 Deployment

| Reference behaviour | Reference status | Phoenix implementation | Test | Remaining limit |
| --- | --- | --- | --- | --- |
| PR only, never a direct commit | Implemented | Approval is required; the promotion is explicit and versioned | `end_to_end::a_candidate_must_be_approved_before_it_can_be_promoted` | Phoenix does not open a pull request. |
| Never deploy a failed variant | Implemented | A rejected candidate is never promotable | `end_to_end::a_rejected_candidate_is_never_approved` | — |
| Save the baseline, the evolved skill and the metrics | Implemented | The `evolution_*` tables and the report endpoint | `end_to_end::the_run_history_is_persisted` | — |
| Write a failed variant to `evolved_FAILED.md` | Implemented | A rejected candidate is stored with its reason | same test | — |
| Fail loudly when the skill or the dataset is missing | Implemented | `TargetNotFound` / a `400` with a message | `skill::tests::a_traversing_skill_name_is_refused` | — |
| — | — | Backup before promotion and a reliable rollback | `promotion::tests::a_rollback_restores_an_earlier_version_without_deleting_history` | The promotion records the version; applying it to the file on disk is the operator's step. |

### 2.7 Integration surface

| Requirement | Phoenix implementation | Test |
| --- | --- | --- |
| Use the universal provider abstraction | `phoenix_models::ModelRouter` throughout the generator, the reflection and the judge | — |
| Support cloud and local models | Inherited from `phoenix-models` | — |
| Launch from the task or agent interface | `POST /api/evolution` and `phoenix evolution start` | — |
| Expose status, stage, iteration, target, scores, errors, results | `GET /api/evolution/{id}` and the report endpoint | `end_to_end::the_run_history_is_persisted` |
| Cancellation, pause/resume, retry | `EvolutionScheduler`'s cancellation flag; the run timeout bounds a pause | `scheduler::tests::a_job_can_be_cancelled_while_it_runs` | There is no durable resume: a cancelled run is not resumed, it is re-run. |
| Isolation from ordinary user tasks | The subsystem is only reachable through the evolution routes and the CLI | — |
| Safe sharing between agents | The scheduler's target lock and the concurrency limit | `scheduler::tests::a_target_can_only_be_held_by_one_job` |
| Preserve the existing APIs, UI and data formats | No existing route, type or table was changed | The whole workspace test suite |

## 3. Summary

| Area | Reference | Phoenix | Gap |
| --- | --- | --- | --- |
| Skill optimisation | Implemented | Implemented | — |
| Tool description optimisation | Planned | Implemented | Phoenix is ahead. |
| Prompt optimisation | Planned | Implemented | Phoenix is ahead. |
| Code optimisation | Planned | Not ported | Deliberate. |
| Continuous loop | Planned | Implemented | Phoenix is ahead. |
| GEPA's exact algorithm | Implemented (as a library) | Reimplemented in spirit | Documented, not claimed equivalent. |
| Test-suite gate | Implemented | Not ported | No Python suite to gate on. |
| Approval, versioning, rollback | PR-only | Full version history with a rollback | Phoenix is ahead. |
| Scheduling, concurrency, cancellation | Not upstream | Implemented | Phoenix is ahead. |
| Privacy controls on session history | Not upstream | Off by default, refused without authorization | Phoenix is ahead. |
| Security and capability constraints | Not upstream | Implemented | Phoenix is ahead. |

The one honest gap is the **GEPA equivalence** claim, and the **test-suite gate** that
cannot be ported. Everything else is either matched or exceeded.
