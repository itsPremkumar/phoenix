# Self-evolution: benchmarks and testing

This document describes what is tested, how to run the tests, and how to run a benchmark
by hand.

---

## 1. The test inventory

| Suite | Location | What it covers |
| --- | --- | --- |
| Unit | `crates/plugins/learning/phoenix-evolution/src/*.rs` (`mod tests`) | The constraint validator, the fitness composite and the length penalty, the judgement parser, the skill parser and reassembler, the path validation, the dataset split, the golden dataset parser, the candidate selection, the Pareto front, the promotion gate, the rollback manager, the scheduler, the configuration validation. |
| Unit | `crates/phoenix-storage/src/evolution.rs` (`mod tests`) | The persistence: experiments, candidates, evaluations, examples, traces, versions, decisions, the rollback that keeps the history, and the restart recovery. |
| Integration | `crates/plugins/learning/phoenix-evolution/tests/end_to_end.rs` | The whole workflow against a real SQLite database: run, persist, approve, promote, roll back, reject, survive a restart, and run two experiments on one target without interfering. |
| Integration | `crates/kernel/phoenix-config` | The `[evolution]` validation. |

### 1.1 The requirements and where they are tested

| Requirement | Test |
| --- | --- |
| Candidate generation and validation | `constraints::tests::*`, `generator::tests::*` |
| Baseline evaluation and candidate scoring | `evaluator::tests::*`, `end_to_end::a_run_evaluates_the_baseline_and_produces_a_candidate` |
| Iterative optimisation and stopping conditions | `engine::tests::a_run_is_bounded_by_its_iteration_limit`, `engine::tests::an_empty_dataset_is_refused` |
| Rejection when quality decreases | `end_to_end::a_candidate_that_does_not_improve_is_not_promoted`, `end_to_end::a_synthetic_dataset_detects_a_candidate_that_drops_content` |
| Security and permission enforcement | `constraints::tests::a_skill_that_weakens_the_policy_is_rejected`, `constraints::tests::a_skill_that_grants_itself_a_capability_is_rejected` |
| Path traversal | `skill::tests::a_traversing_skill_name_is_refused`, `skill::tests::a_control_character_in_a_skill_name_is_refused` |
| Concurrent jobs | `scheduler::tests::a_target_can_only_be_held_by_one_job`, `scheduler::tests::the_concurrency_limit_is_enforced`, `end_to_end::two_runs_of_the_same_target_do_not_overwrite_one_another` |
| Provider failure, timeout and cancellation | `scheduler::tests::a_job_can_be_cancelled_while_it_runs`, `scheduler::tests::cancelling_a_finished_job_is_refused`; the engine records a generator failure and stops rather than pretending it succeeded |
| Storage persistence and restart recovery | `storage::evolution::tests::the_data_survives_a_restart`, `end_to_end::the_run_survives_a_restart` |
| Promotion approval, backup and rollback | `end_to_end::a_candidate_must_be_approved_before_it_can_be_promoted`, `end_to_end::a_promotion_keeps_the_previous_version_so_it_can_be_restored`, `promotion::tests::a_rollback_restores_an_earlier_version_without_deleting_history` |
| Reproducibility | `fitness::tests::the_heuristic_judge_is_deterministic`, `dataset::tests::the_split_is_deterministic_and_covers_every_example`, `candidate::tests::a_tie_keeps_the_earlier_candidate` |
| Phoenix compatibility | The whole workspace build and test suite; the evolution crate depends only on existing Phoenix crates |
| Privacy controls | `engine::tests::the_session_history_source_needs_authorization`, `end_to_end::the_session_history_source_needs_an_explicit_authorization` |
| No silent promotion | `promotion::tests::a_candidate_that_fails_a_constraint_is_not_promoted`, `promotion::tests::a_regressing_candidate_is_not_promoted`, `promotion::tests::a_candidate_that_does_not_improve_is_not_promoted` |

## 2. Running the tests

```powershell
# The evolution subsystem only.
cargo test -p phoenix-evolution

# The persistence layer.
cargo test -p phoenix-storage

# The whole workspace.
cargo test --workspace --no-fail-fast
```

The end-to-end suite writes to a temporary directory, so it can be run in parallel with
everything else and leaves nothing behind.

## 3. The benchmark procedure

A benchmark measures a candidate against a **fixed** dataset. The procedure below is the
one the subsystem is built around.

### 3.1 Prepare a dataset

The dataset is a JSON array:

```json
[
  {
    "id": "release-tag-first",
    "task_input": "Cut a release for version 2.4.0.",
    "expected_behavior": "The answer tags the repository, publishes the release notes, and states the version it tagged."
  }
]
```

`id` is optional; `task_input` and `expected_behavior` are required.

Two samples ship with the repository:

- `examples/evolution/release-golden.json` — eight release tasks with prose rubrics;
- `examples/evolution/regression-guard.json` — four minimal tasks with a keyword rubric.

> **Use a golden dataset, not a synthetic one, to measure an improvement.** A synthetic
> dataset is derived from the artifact, so it mirrors the artifact's own wording: it is an
> excellent regression detector and a poor improvement detector, because the baseline
> already matches it best. A golden dataset's requirements are written independently of the
> artifact, so a candidate that really covers them scores higher.

### 3.2 Run the benchmark

```powershell
phoenix evolution start `
  --kind skill `
  --name release `
  --dataset-source golden `
  --dataset examples/evolution/release-golden.json
```

The output reports the baseline score, the best score, whether the run improved, and every
candidate with its state and rejection reason.

### 3.3 Inspect the result

```powershell
phoenix evolution show <experiment-id>        # the experiment, the candidates, the decisions
phoenix evolution candidates <experiment-id>  # the candidates and their scores
phoenix evolution report <experiment-id>      # the exportable JSON report
```

The report contains the experiment, every candidate with its state and score, every
evaluation, and every decision. It is a plain JSON document, so it can be diffed between
two runs or archived as a benchmark result.

### 3.4 Promote, and undo it if needed

```powershell
phoenix evolution approve <experiment-id> --reason "reviewed the diff"
phoenix evolution promote <experiment-id>
phoenix evolution rollback <experiment-id>              # back to the previous version
phoenix evolution rollback <experiment-id> --version 1  # back to a specific version
```

## 4. Reproducibility

The deterministic judge and the deterministic split make a benchmark reproducible:

- the same dataset always produces the same train/validation/holdout partition;
- the same artifact always produces the same score under `HeuristicJudge`;
- a tie between two candidates always goes to the earlier one.

What is **not** reproducible is a provider-backed run: a model's answer varies between
runs, so the scores vary with it. This is why the deterministic judge exists and why the
default is a deterministic evaluation with a golden dataset. For a benchmark that has to be
comparable across weeks, use the golden dataset and the deterministic judge.

## 5. Measuring the real agent

The static evaluation scores the artifact's own text against the rubric. It is a proxy for
"does this skill say the right things", not a task success rate.

To measure the *agent*, the dataset's `expected_behavior` should be a rubric an LLM judge
can apply to the agent's actual answer, and the evaluation should run with a provider
configured. The `LlmJudge` then scores correctness, procedure following and conciseness
separately, and the metrics record the success rate, the duration, the token usage and the
provider failures alongside the score.

A rule of thumb for a real measurement:

1. Write at least eight golden examples that cover the *steps* of the skill, not its
   wording.
2. Give each example a rubric that names what a good answer must contain, so the judge has
   something concrete to check.
3. Use the holdout split for the final comparison — the subsystem already does this.
4. Run the benchmark twice before and after a change, and compare the reports.

## 6. The known limits of the measurement

- **The deterministic judge is keyword overlap.** It rewards coverage of the rubric's
  terms, not truth. It cannot tell a correct answer from a plausible-sounding wrong one.
- **A small dataset is noisy.** With four to eight examples, a one-example difference can
  flip the result. Use the confidence threshold in the configuration when the difference
  between two runs is small.
- **The static evaluation does not run the agent's tools.** It measures the instructions,
  not the behaviour they produce in a real session.
- **The synthetic dataset is derived from the artifact.** See the note above.
- **The session-history source is not implemented.** The switch and the guard are in place
  and tested, but no miner reads the transcripts.
