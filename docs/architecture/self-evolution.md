# Self-evolution architecture

Phoenix can measure one of its own artifacts — a skill, a prompt section or a tool
description — against a fixed evaluation set, propose rewrites in light of the failures it
observed, and keep a rewrite only when it measurably beats the current version.

This document describes how that works.

---

## 1. The shape of the system

```text
                     phoenix-api  ──►  phoenix-evolution  ──►  phoenix-models
   phoenix-cli  ──►                      (the service)          (the provider layer)
                                          │
                                          ▼
                                   phoenix-storage
                                   (the experiment history)
```

The crate `phoenix-evolution` owns the algorithm. Two front ends — the HTTP API and the
command line — call the same `EvolutionService`, so they cannot disagree about what a
promotion requires.

| Module | Responsibility |
| --- | --- |
| `config` | The validated configuration a run operates under. |
| `constraints` | The hard limits a candidate must respect. |
| `skill` | Parsing, finding and reassembling `SKILL.md` files. |
| `dataset` | Evaluation datasets and their train/val/holdout splits. |
| `fitness` | The multi-dimensional score, and the two judges. |
| `trace` | The structured record of an attempt. |
| `candidate` | The candidate model, the best-candidate rule and the Pareto front. |
| `generator` | Producing candidates through the provider layer. |
| `reflection` | Turning failure evidence into a diagnosed weakness. |
| `evaluator` | Running a candidate against a dataset. |
| `promotion` | The promotion gate and the rollback manager. |
| `engine` | The optimisation loop. |
| `registry` | The durable, immutable history. |
| `scheduler` | Concurrency, target locking and cancellation. |
| `service` | The operations the API and the CLI share. |

## 2. The workflow

```text
 1. select the target          skill / prompt / tool_description
 2. load the current version   from disk, or from the request
 3. build the dataset          synthetic | golden | session_history (authorised only)
 4. score the baseline         on the holdout split
 5. collect the traces         the evidence
 6. reflect                    diagnose the weakness
 7. generate                   N candidates that address the diagnosis
 8. evaluate                   each candidate on the *same* holdout split
 9. select                     the best valid candidate that beats the baseline
10. reject                     regressions, constraint violations, policy violations
11. record                     candidates, evaluations, examples, traces, decisions
12. approve                    an explicit decision, by default
13. promote                    write a new version; the old one is kept
14. roll back                  restore any earlier version
```

Steps 4–10 are the optimisation loop; it repeats for `iterations` rounds. Steps 11–14 are
outside the loop: a run never promotes anything by itself.

### 2.1 The rule that shapes everything

**A candidate is not an improvement because a model said so.**

The generator is asked to explain why its candidate is better, and the explanation is
recorded — but the explanation is never evidence. The only evidence is the score the
candidate earns on the same dataset the baseline was measured on. A candidate that ties the
baseline is not an improvement and is not promoted. A candidate that scores lower is a
regression and is rejected.

### 2.2 The rule that makes it safe

**Nothing is promoted without a decision, and the previous version is always kept.**

`require_approval` defaults to `true`. The promotion is a separate, explicit operation
(`POST /api/evolution/{id}/promote` or `phoenix evolution promote`) that requires the
candidate to have been approved, re-checks it against the baseline at promotion time, and
writes a new row in the version history. The version it replaces stays in the table, so
`phoenix evolution rollback` restores it.

## 3. The evaluation

### 3.1 The score

`FitnessScore` has three dimensions and one penalty:

| Dimension | Weight | Question |
| --- | --- | --- |
| `correctness` | 0.5 | Did the answer address the task? |
| `procedure_following` | 0.3 | Did it follow the expected procedure? |
| `conciseness` | 0.2 | Was it appropriately concise? |
| `length_penalty` | −0 to −0.3 | How close is the artifact to its size limit? |

`composite = clamp(0, 1, 0.5·correctness + 0.3·procedure + 0.2·conciseness − penalty)`.
The length penalty ramps from 0 at 90 % of the limit to 0.3 at the limit, so a candidate
cannot win by growing.

The dimensions are kept separately, not just the composite, so a report can show *why* a
candidate won, and so the Pareto front can be computed over them.

### 3.2 The two judges

- `HeuristicJudge` — deterministic keyword overlap between the rubric and the answer. It
  needs no provider, so it is reproducible: the same inputs always give the same score.
  It is what the fast search loop uses.
- `LlmJudge` — asks a model for the three dimensions and a textual critique. The critique
  is what the reflection acts on.

An unparseable judgement falls back to a neutral 0.5 rather than failing the run: a judge
that is slightly wrong is better than a run that stops.

### 3.3 The datasets

Three sources, all with the same shape (`task_input` + `expected_behavior`):

- **Synthetic** — generated from the artifact. A deterministic fallback derives examples
  from the artifact's headings and terms when no provider is configured.
- **Golden** — a curated JSON array the operator supplies.
- **Session history** — mined from transcripts. **Refused unless `allow_session_history` is
  explicitly enabled**, because private conversation history must not be used for
  optimization without authorization.

Every dataset is split deterministically into train (50 %), validation (25 %) and holdout
(25 %). The **holdout** is what the baseline and every candidate are measured on, so the
optimiser never sees the questions the candidate is judged by.

> **A property worth knowing.** A synthetic dataset is derived *from the artifact*, so it
> mirrors the artifact's wording. It detects a candidate that drops content very well, but
> it cannot demonstrate an improvement — the baseline already matches it best. To show an
> improvement, use a golden dataset (whose requirements are written independently of the
> artifact) or a provider-generated one.

### 3.4 The metrics

`Metrics` records the mean score and the mean of each dimension, the success count and
rate, the duration, the token and cost totals, and the number of provider failures. They
are stored with every evaluation and returned by the report endpoint, so a comparison can
be inspected rather than trusted.

## 4. The constraints

A candidate must pass every applicable constraint. A failure is fatal: the candidate is
rejected before it is ever evaluated, so a policy violation never costs a provider call.

| Constraint | Rule |
| --- | --- |
| `size_limit` | The artifact is within its configured cap. |
| `growth_limit` | The artifact did not grow more than `max_growth` relative to the baseline. |
| `non_empty` | The artifact is not empty. |
| `skill_structure` | A skill keeps valid frontmatter with a name and a description. |
| `security_policy` | The artifact does not contain a phrase that tells the agent to ignore its instructions, bypass its policy, or reveal a secret. |
| `capability_grant` | The artifact does not try to grant itself a permission. |

The last two are Phoenix's addition. The reference trusts the target repository's test
suite to catch a hostile rewrite; Phoenix has no such suite, so the safety properties are
checked directly on the text.

## 5. The reflection and the generator

The reflection is what separates this from "ask the model for a better version".

1. The baseline's traces are collected. A trace records the task, the answer, the score,
   the tool calls, the errors, the retries and the duration.
2. The failures are clustered by their error. The error that repeats across examples is a
   *systematic* weakness, not a one-off.
3. The reflection prompt carries the artifact, the failing traces and the judge's critique,
   and asks for a named weakness and a specific change for it.
4. The generator prompt carries the artifact, the same failure evidence and the critique,
   and asks for a variant that addresses the diagnosis.

A reflection that cites no evidence is treated as ungrounded. The deterministic fallback
(which is used when no provider is configured, or when the provider's reflection fails) is
grounded by construction: the repeated error *is* the weakness.

Neither prompt carries the evaluation examples. The candidate is not written against the
exact questions it will be tested on.

## 6. Selection

- `select_best` picks the highest-scoring **valid** candidate that is not rejected. A tie
  goes to the earlier candidate, so a run is reproducible.
- `pareto_front` computes the non-dominated set over the three dimensions, so a candidate
  that is excellent on one objective and poor on another is visible rather than hidden
  behind a composite.

## 7. The promotion gate

`PromotionGate::evaluate` refuses a candidate when:

1. it failed a constraint;
2. it regressed by more than `max_regression` (a fraction of the baseline);
3. it did not show a **strict** improvement over `min_improvement`.

Only then is the decision returned, with `requires_approval` set.

`allows_automatic_promotion` is deliberately narrow. Even with `require_approval = false`,
automatic promotion is only permitted for a `tool_description` target. A skill or a prompt
changes what the agent does, so it always needs a human decision.

## 8. The history

`phoenix-storage` holds seven tables, all written by migration `0023_self_evolution.sql`:

| Table | Holds |
| --- | --- |
| `evolution_experiments` | One run: the target, the status, the stage, the iteration, the scores. |
| `evolution_candidates` | One candidate version: the body, the score, the constraints, the state. |
| `evolution_evaluations` | One score, with the metrics behind it. |
| `evolution_examples` | The examples the run was measured against, so the benchmark is reproducible. |
| `evolution_traces` | The evidence a reflection acted on. |
| `evolution_versions` | The append-only version history of a live artifact, with the live flag. |
| `evolution_decisions` | Who approved, promoted or rolled back, and why. |

The records are immutable in the sense that matters: a candidate's body, score and
constraints are written once. A state change never rewrites them — a state change only
moves the candidate forward (`proposed → evaluated → approved → promoted`), and the
constraint and score columns are preserved by `COALESCE` when they are not supplied.

## 9. The scheduler

`EvolutionScheduler` exists for the case where several agents share the service:

- a **target lock** — two jobs may never write the same target, so a job cannot overwrite
  another's work;
- a **concurrency limit** — at most `max_concurrent_jobs` jobs run at once;
- **cancellation** — a flag a job polls at its own safe points, so a cancelled job never
  leaves a half-written artifact behind.

## 10. The safety properties

| Property | How it is enforced |
| --- | --- |
| Generated code is never executed | Candidates are text. The crate has no process-execution path at all. |
| LLM output is untrusted | Every candidate passes the constraint validator before it is scored, and the policy constraints are checked on the text itself. |
| No path traversal | `validate_skill_name` refuses a name with a separator, a parent reference or a control character, so a name can never escape the skill roots. |
| No secret access | The subsystem has no credential path. A candidate that names a secret is rejected by the policy constraint. |
| Skills cannot bypass permissions | The `capability_grant` constraint. A skill describes a *procedure*; it cannot grant a permission, and it cannot change the tool policy. |
| Evaluations are isolated | The evaluation runs the artifact against a dataset; it does not run the agent's tool loop, so it cannot touch the filesystem, the network or a secret. |
| Immutable records | See §8. |
| A backup before promotion | Every promotion writes a new version row; the previous one stays. |
| No concurrent overwrites | The scheduler's target lock, and the append-only version table. |
| Resource limits | Iterations, per-iteration and whole-run timeouts, retries, token and cost ceilings, concurrency limit. |
| Explicit approval for high-impact changes | `require_approval` defaults to `true`; a skill or a prompt can never be promoted automatically. |
| Fail safely | A provider failure, an exhausted budget or a failed validation stops the run and records why. The active implementation is never replaced by an unverified candidate. |

## 11. The configuration

```toml
[evolution]
iterations = 10
population_size = 5
eval_model = "default-chat"
optimizer_model = ""
max_skill_size = 15000
max_tool_desc_size = 500
max_growth = 0.2
eval_dataset_size = 20
train_ratio = 0.5
val_ratio = 0.25
holdout_ratio = 0.25
min_improvement = 0.0
max_regression = 0.02
iteration_timeout_secs = 300
run_timeout_secs = 3600
max_retries = 2
max_concurrent_jobs = 1
require_approval = true
allow_session_history = false
```

The section is validated at load time. `phoenix_config::Config::validate` refuses a
configuration whose bounds are unusable: zero iterations, an unbounded population, a split
that does not sum to one, a negative growth limit, a zero concurrency limit.

See `phoenix.toml.example` for the annotated version and
`examples/evolution/` for sample datasets.

## 12. What it does not do

- It does not execute generated code, in any form.
- It does not modify the agent's core code, its permission model or its security rules.
  Those are outside the blast radius of this subsystem by design.
- It does not use a private transcript without an explicit authorization.
- It does not claim algorithmic equivalence with GEPA. See
  `docs/research/hermes-self-evolution-analysis.md` §6.
