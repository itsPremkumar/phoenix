# Hermes Agent Self-Evolution — research and analysis

**Reference:** <https://github.com/NousResearch/hermes-agent-self-evolution>
**Licence:** MIT, © 2026 Nous Research
**Reviewed:** the whole tree at the time of writing — `evolution/core`, `evolution/skills`,
`evolution/tools`, `evolution/code`, `evolution/monitor`, `evolution/prompts`, `tests/`,
`datasets/`, `PLAN.md`, `README.md`, `pyproject.toml`.

This document records what the reference project *actually* does, separates that from what it
only *plans* to do, and explains what was ported into Phoenix and what was not.

---

## 1. What the reference project is

Hermes Agent Self-Evolution is a Python research prototype that improves an AI agent's
**skill files** by proposing rewrites, measuring them against an evaluation set, and keeping
the rewrite only when it measurably wins.

Its stated inspiration is DSPy's `GEPA` (Genetic-Pareto), a reflective prompt optimiser.
The reference drives GEPA through DSPy's programmatic API; the optimisable parameter is the
*text of a skill file*.

It is **not** a general agent self-modification framework, and it is **not** a runtime. It is
an offline optimisation script that reads skill files, writes new ones and emits a report.

## 2. Implemented versus planned

This distinction matters, because most of the reference's public surface is a plan.

| Phase | Scope | Status upstream | Status in Phoenix |
| --- | --- | --- | --- |
| 1 | Skill files (`SKILL.md`) | **Implemented** | **Implemented** (`skill` target) |
| 2 | Tool descriptions | Planned | **Implemented** (`tool_description` target) |
| 3 | System prompt | Planned | **Implemented** (`prompt` target) |
| 4 | Tool *code* (via "Darwinian Evolver") | Planned, external CLI, AGPL v3 | **Not implemented**, and deliberately so — see §7 |
| 5 | Continuous / scheduled loop | Planned | **Implemented** (`evolution_scheduler`, bounded by budgets) |

The upstream repository's own `PLAN.md` describes phases 2–5 as future work. The upstream
`datasets/` directory contains only a `.gitkeep`: **no real evaluation dataset ships with
the reference**, and the `reports/` directory holds a single PDF.

Everything below describes the phase-1 implementation, which is the only phase that runs.

## 3. The upstream algorithm

### 3.1 Configuration — `evolution/core/config.py`

`EvolutionConfig` is a frozen dataclass. Its defaults are the reference's budget:

| Field | Default | Meaning |
| --- | --- | --- |
| `iterations` | 10 | Optimisation rounds |
| `population_size` | 5 | Candidates per round |
| `max_skill_size` | 15 000 | Hard cap on a skill file |
| `max_tool_desc_size` | 500 | Cap on a tool description |
| `max_param_desc_size` | 200 | Cap on a parameter description |
| `max_prompt_growth` | 0.2 | Largest relative growth allowed |
| `eval_dataset_size` | 20 | Examples in the evaluation set |
| splits | 0.5 / 0.25 / 0.25 | train / val / holdout |
| `run_pytest` | `True` | Run the target repo's test suite as a gate |
| `run_tblite` | `False` | Run the optional regression benchmark |
| `tblite_regression_threshold` | 0.02 | Allowed regression for the optional benchmark |
| models | `gpt-4.1` / `gpt-4.1-mini` | Optimiser / evaluator |

### 3.2 Constraints — `evolution/core/constraints.py`

`ConstraintValidator` rejects a candidate when it:

- exceeds the size cap;
- grows more than `max_prompt_growth` relative to the baseline;
- is empty;
- has malformed skill frontmatter;
- breaks the target repository's test suite (`run_pytest`).

A failure is fatal: the candidate is discarded, never repaired.

### 3.3 Fitness — `evolution/core/fitness.py`

`FitnessScore` is three dimensions plus a penalty:

- `correctness` (weight 0.5)
- `procedure_following` (weight 0.3)
- `conciseness` (weight 0.2)
- a `length_penalty` that ramps from 0 at 90 % of the size cap to 0.3 at the cap;
- `composite = max(0, raw − penalty)`.

Two judges exist:

- `LLMJudge` — a DSPy signature asking a model for the three dimensions and a textual
  critique.
- `skill_fitness_metric` — a fast, deterministic **keyword-overlap** proxy used while the
  optimiser is searching.

### 3.4 The skill module — `evolution/skills/skill_module.py`

`SkillModule` exposes the skill text as a DSPy optimisable parameter and uses
`ChainOfThought` to answer a task while following the skill. `load_skill` parses the YAML
frontmatter and the body separately; `reassemble_skill` writes the body back while
**preserving the original frontmatter**.

### 3.5 The orchestration — `evolution/skills/evolve_skill.py`

`evolve()` runs ten steps:

1. Locate the skill and the dataset; `sys.exit(1)` if either is missing.
2. Split the dataset into train / val / holdout.
3. Measure the baseline on the holdout set.
4. Ask GEPA (falling back to MIPROv2) for a candidate population, seeded with the failure
   traces.
5. Evaluate every candidate on the holdout set.
6. Keep the best candidate that beats the baseline.
7. Reject regressions and invalid candidates.
8. Save `evolved_skill.md`, `baseline_skill.md` and `metrics.json` under
   `output/<skill>/<timestamp>/`.
9. Emit an improvement report.
10. **Never deploy.** A failed variant is written to `evolved_FAILED.md` and the run stops.

Upstream's guardrails: the full pytest suite must pass, skill ≤ 15 KB, tool description
≤ 500 characters, no mid-conversation changes, semantic preservation, and **PR-only — never
a direct commit**.

## 4. Dependencies and licensing

| Dependency | Licence | Use in Phoenix |
| --- | --- | --- |
| DSPy | MIT | **Not used.** The reflective loop is reimplemented directly against Phoenix's provider layer. |
| GEPA | MIT | **Not used as a library.** Its *ideas* (population, reflection, Pareto selection) are reimplemented; see §6. |
| "Darwinian Evolver" | **AGPL v3** | **Not used.** It is an external CLI, and AGPL is incompatible with Phoenix's distribution. |
| `pytest` | MIT | **Not applicable.** Phoenix has no Python test suite to gate on. |

Phoenix's own licence is MIT, and every dependency added for this work
(`serde`, `serde_json`, `thiserror`, `tokio`, `tracing`, `uuid`, `sha2`, `chrono`, `base64`,
`async-trait`) is MIT or Apache-2.0. **No new third-party dependency was introduced by the
evolution subsystem** — it reuses `phoenix-models`, `phoenix-skills`, `phoenix-storage`,
`phoenix-core` and `phoenix-config`, which the workspace already depended on.

## 5. Mapping onto Phoenix

The reference is a Python script that talks to DSPy and a filesystem. Phoenix is a Rust
workspace with its own agent runtime, provider abstraction, storage layer and configuration.
The port therefore keeps the *algorithm* and replaces every piece of *plumbing*.

| Reference concept | Phoenix implementation |
| --- | --- |
| `EvolutionConfig` (dataclass) | `phoenix_evolution::config::EvolutionConfig`, fed from `phoenix_config::EvolutionSettings` (`[evolution]` in `phoenix.toml`) |
| `ConstraintValidator` | `phoenix_evolution::constraints::ConstraintValidator` — size, growth, non-empty, skill structure, security policy, capability-grant policy |
| `FitnessScore` | `phoenix_evolution::fitness::FitnessScore` — same weights, same length-penalty ramp, same composite |
| `LLMJudge` (DSPy) | `phoenix_evolution::fitness::LlmJudge` — the same three dimensions through `phoenix_models::ModelRouter` |
| `skill_fitness_metric` | `phoenix_evolution::fitness::HeuristicJudge` — deterministic keyword overlap, used for the fast search loop and for reproducible benchmarks |
| `SkillModule` / `load_skill` / `reassemble_skill` | `phoenix_evolution::skill::{SkillDocument, find_skill, validate_skill_name}` |
| `SkillDatasetBuilder` | `phoenix_evolution::dataset::SyntheticDatasetBuilder` plus `GoldenDataset` and `DatasetSource::SessionHistory` |
| DSPy/GEPA optimiser call | `phoenix_evolution::generator::CandidateGenerator` (provider) and `phoenix_evolution::reflection::ReflectionEngine` |
| `evolve()` ten-step loop | `phoenix_evolution::engine::EvolutionEngine::run` |
| `output/<skill>/<timestamp>/metrics.json` | `phoenix_storage::evolution` tables, plus the exportable report at `GET /api/evolution/{id}/report` |
| PR-only deployment | `phoenix_evolution::promotion::PromotionGate` + `EvolutionService::promote` (explicit approval, versioned, reversible) |
| — (not upstream) | `phoenix_evolution::scheduler::EvolutionScheduler` — concurrency, target locking, cancellation |
| — (not upstream) | `phoenix_evolution::registry::CandidateRegistry` — immutable, restart-survivable history |
| — (not upstream) | `phoenix_evolution::service::EvolutionService` — the operations the HTTP API and the CLI share |

## 6. GEPA: what was reproduced, and what was not

**Reproduced.**

- A **candidate population** per iteration (`population_size`).
- **Version tracking**: every candidate is a numbered version with its parent recorded.
- **Execution feedback**: the traces of every attempt are captured and stored.
- **Reflection-guided generation**: the generator prompt carries the *failure evidence*, not
  just the current text, so a candidate is proposed in response to a diagnosed weakness. A
  reflection that cites no evidence is treated as ungrounded.
- **Iterative refinement**: the loop runs for `iterations` rounds, bounded by time and
  budget.
- **Evaluation-based selection**: the best *valid* candidate that beats the baseline wins;
  ties go to the earlier candidate, so a run is reproducible.
- **Pareto selection**: `phoenix_evolution::candidate::pareto_front` implements the
  non-dominated front over the three fitness dimensions, so a run can expose a candidate
  that is strong on one objective and weak on another instead of hiding it behind a single
  composite.
- **Budgets and stopping criteria**: iterations, per-iteration and whole-run timeouts,
  retries, token and cost ceilings, and the concurrency limit.
- **Experiment history**: every experiment, candidate, evaluation, example, trace and
  decision is persisted and replayable.

**Not reproduced, and why.**

- **GEPA's own algorithm.** Phoenix does not depend on GEPA. The upstream reference calls
  DSPy's `GEPA` optimiser; Phoenix issues its own prompts to `phoenix_models::ModelRouter`
  and drives the loop itself. The *behaviour* is GEPA-shaped; the *implementation* is not
  GEPA's. **No claim of algorithmic equivalence is made**, and no differential test against
  upstream GEPA exists.
- **GEPA's Pareto-aware candidate merging.** Phoenix computes the Pareto front for
  *reporting and selection* but does not merge candidates along the front the way GEPA's
  `CandidateSelector` does.
- **MIPROv2 fallback.** The upstream loop falls back to DSPy's MIPROv2 optimiser when GEPA
  is unavailable. Phoenix has one generator path, so there is nothing to fall back to.
- **DSPy's tracing, caching and persistence.** Not applicable.
- **The upstream pytest gate.** Phoenix has no Python test suite in the target repository.
  The equivalent gate is the constraint validator plus the regression check against the
  holdout set, both of which are implemented.

## 7. Why phase 4 (tool code evolution) is not ported

The upstream plan proposes letting an external tool ("Darwinian Evolver") rewrite tool
*implementation code*. Phoenix does not do this, for three independent reasons:

1. **Licence.** Darwinian Evolver is AGPL v3. Linking or invoking it from an MIT
   distribution is a licensing problem the operator has to solve, not the port.
2. **Safety.** Phoenix must never execute generated code in the main process. The upstream
   design runs the generated code in the target repository's test suite, which is a
   different trust boundary from Phoenix's own process.
3. **Scope.** Phoenix already has a code-editing surface (`phoenix-apply-patch`) with its own
   review and approval flow. A second, self-modifying code path would compete with it.

Phoenix's tool-description target optimises the *text* a model sees when it chooses a tool.
That is the part of phase 2 and 3 that can be done safely, and it is implemented.

## 8. Evaluation datasets

The reference supports three sources, and so does Phoenix, with one deliberate difference.

| Source | Upstream | Phoenix | Note |
| --- | --- | --- | --- |
| Synthetic | LLM-generated from the skill | `DatasetSource::Synthetic` | Provider-generated when a model is configured; a deterministic fallback otherwise. |
| Golden | Curated set | `DatasetSource::Golden` | A JSON array of `{task_input, expected_behavior}`. |
| Session history | Mined from transcripts | `DatasetSource::SessionHistory` | **Off by default.** Phoenix refuses to use it unless `allow_session_history = true` is set explicitly. |

The difference is deliberate. Upstream mines transcripts freely; Phoenix treats private
conversation history as sensitive data and requires an explicit authorization before it is
used for optimization.

**A property of the synthetic source that is easy to miss.** A synthetic dataset is derived
*from the artifact under test*, so it mirrors the artifact's own wording. It therefore
detects a candidate that *drops* content (a regression) very well, but it cannot demonstrate
an improvement: the baseline already matches it best. To demonstrate an improvement, use a
**golden** dataset, whose requirements are written independently of the artifact, or a
provider-generated dataset. This is covered by the tests in
`crates/plugins/learning/phoenix-evolution/tests/end_to_end.rs`.

## 9. Upstream guardrails and where they live in Phoenix

| Upstream guardrail | Phoenix implementation | Test |
| --- | --- | --- |
| Skill ≤ 15 KB | `max_skill_size` | `constraints::tests::an_oversized_skill_is_rejected` |
| Tool description ≤ 500 chars | `max_tool_desc_size` | `constraints::tests::an_oversized_skill_is_rejected` |
| Growth ≤ 20 % | `max_growth` | `constraints::tests::a_skill_that_grows_too_much_is_rejected` |
| Valid frontmatter | `check_skill_structure` | `constraints::tests::a_skill_without_frontmatter_is_rejected` |
| Test suite must pass | Holdout regression check | `end_to_end::a_candidate_that_does_not_improve_is_not_promoted` |
| Semantic preservation | The candidate is scored on the *same* dataset as the baseline | `end_to_end::a_synthetic_dataset_detects_a_candidate_that_drops_content` |
| PR only, never a direct commit | Explicit approval, versioned promotion, reversible | `end_to_end::a_candidate_must_be_approved_before_it_can_be_promoted` |
| Never deploy a failed variant | A failed candidate is stored as `rejected` and is never promotable | `end_to_end::a_rejected_candidate_is_never_approved` |
| — (not upstream) | No generated code is ever executed | By construction: candidates are text, and the crate has no process-execution path |
| — (not upstream) | A candidate may not weaken the policy | `constraints::tests::a_skill_that_weakens_the_policy_is_rejected` |
| — (not upstream) | A candidate may not grant itself a capability | `constraints::tests::a_skill_that_grants_itself_a_capability_is_rejected` |

## 10. Known differences a reader should not mistake for bugs

1. **The evaluator scores a *static* artifact when no provider is configured.** With a
   provider, the evaluation actually runs the artifact against each example and judges the
   answer. Without one, the artifact itself is scored against the rubric. The latter keeps
   the pipeline exercisable and reproducible offline; it is a proxy, not a task success rate.
2. **The length penalty is measured in characters, not bytes.** The upstream limit is in
   characters as well, but the comparison is now against Phoenix's own configured limits.
3. **The holdout split is used for the baseline and the candidates alike.** Upstream also
   evaluates on the holdout; Phoenix makes the same choice so the comparison is like for
   like.
4. **No `pytest` gate.** See §6.
5. **No PR creation.** Phoenix's promotion writes a version into its own store. Opening a
   pull request remains the operator's action, or can be wired to their forge.

## 11. Summary

The reference is a focused, well-guarded script that proves one idea: an agent's own
instructions can be improved by a reflective loop, and the improvement must be *measured*.
Phoenix now owns that loop natively, in Rust, with Phoenix's provider layer, Phoenix's
storage, Phoenix's configuration and Phoenix's approval model — and it extends it with the
parts upstream only planned: tool descriptions, system prompts, a bounded scheduler, and a
versioned, reversible promotion path.
