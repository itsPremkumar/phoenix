# Self-evolution: implementation and migration record

This document records what was built, where it lives, and how the reference was adapted.
It is the companion to `docs/architecture/self-evolution.md` (how it works) and
`docs/research/hermes-self-evolution-analysis.md` (what the reference does).

---

## 1. What was added

| Path | What it is |
| --- | --- |
| `crates/plugins/learning/phoenix-evolution/` | The whole subsystem. A new workspace member. |
| `migrations/0023_self_evolution.sql` | The seven tables that hold the experiment history. |
| `crates/phoenix-storage/src/evolution.rs` | The typed repository over those tables. |
| `crates/kernel/phoenix-config/src/lib.rs` | The `[evolution]` section and its validation. |
| `crates/hosts/phoenix-api/src/routes/evolution.rs` | The HTTP surface. |
| `crates/hosts/phoenix-cli/src/evolution.rs` | The command-line surface. |
| `examples/evolution/*.json` | Sample golden and regression datasets. |
| `docs/architecture/self-evolution.md` | The design. |
| `docs/research/hermes-self-evolution-analysis.md` | The reference analysis. |
| `docs/testing/self-evolution-benchmarks.md` | The benchmark procedure and the results. |
| `docs/implementation/self-evolution-migration.md` | This document. |

**No existing Phoenix feature was removed, disabled or replaced.** The change to the
workspace is additive: one new member, one new migration, one new configuration section,
one new route module, one new CLI subcommand.

## 2. Why a new crate, and not thirteen

The task suggested one module per concern. Phoenix's own convention is a crate per
*subsystem*, with the modules inside it. Thirteen crates would mean thirteen `Cargo.toml`
files, thirteen compilation units and thirteen places to look, for code that is only ever
used together. The suggested modules are therefore **submodules of one crate**,
`phoenix-evolution`, with the responsibilities kept separate.

What was reused rather than rebuilt:

| Phoenix component | Used for |
| --- | --- |
| `phoenix-models` (`ModelRouter`) | The provider abstraction: the generator, the reflection engine and the LLM judge all go through it, so the circuit breaker, the retry path, the usage sink and the cloud/local model support all come for free. |
| `phoenix-skills` (`default_skill_dirs`) | The skill roots. An evolution run operates on exactly the skills the agent can load. |
| `phoenix-storage` (`Store`) | The persistence layer, the blocking pool and the `spawn_blocking` discipline. |
| `phoenix-core` (`PhoenixError`, `EventId`) | The error taxonomy and the identifiers. |
| `phoenix-config` | The operator-facing configuration and its validation. |
| `phoenix-identity` | The principal, for the API routes. |

**No new third-party dependency was added.** The crate uses only what the workspace already
depended on: `serde`, `serde_json`, `thiserror`, `tokio`, `tracing`, `uuid`, `chrono`,
`sha2`, `base64`, `async-trait`.

## 3. The mapping from the reference

| Reference (`hermes-agent-self-evolution`) | Phoenix |
| --- | --- |
| `evolution/core/config.py` → `EvolutionConfig` | `phoenix_evolution::config::EvolutionConfig` |
| `evolution/core/constraints.py` → `ConstraintValidator` | `phoenix_evolution::constraints::ConstraintValidator` |
| `evolution/core/fitness.py` → `FitnessScore` | `phoenix_evolution::fitness::FitnessScore` |
| `evolution/core/fitness.py` → `LLMJudge` | `phoenix_evolution::fitness::LlmJudge` |
| `evolution/core/fitness.py` → `skill_fitness_metric` | `phoenix_evolution::fitness::HeuristicJudge` |
| `evolution/skills/skill_module.py` → `load_skill` / `reassemble_skill` | `phoenix_evolution::skill::SkillDocument` |
| `evolution/core/dataset_builder.py` | `phoenix_evolution::dataset::SyntheticDatasetBuilder` |
| DSPy `GEPA` optimiser call | `phoenix_evolution::generator::CandidateGenerator` |
| (GEPA's reflective feedback) | `phoenix_evolution::reflection::ReflectionEngine` |
| `evolution/skills/evolve_skill.py` → `evolve()` | `phoenix_evolution::engine::EvolutionEngine::run` |
| `output/<skill>/<timestamp>/metrics.json` | `phoenix_storage::evolution` + `GET /api/evolution/{id}/report` |
| PR-only deployment | `phoenix_evolution::service::EvolutionService::promote` |
| — | `phoenix_evolution::registry::CandidateRegistry` |
| — | `phoenix_evolution::scheduler::EvolutionScheduler` |
| — | `phoenix_evolution::promotion::RollbackManager` |

The weights, the length-penalty ramp, the size caps, the growth cap, the split ratios and
the dataset size all come from the reference's defaults. The full comparison, including
what was *not* reproduced and why, is in
`docs/research/hermes-self-evolution-analysis.md`.

## 4. The deviations, and why

| Deviation | Reason |
| --- | --- |
| The `pytest` gate is not ported | Phoenix has no Python test suite in the target repository. The equivalent gate is the constraint validator plus the holdout regression check. |
| DSPy and GEPA are not dependencies | GEPA's behaviour is reproduced by Phoenix's own loop, driven through `phoenix-models`. Using GEPA as a library would have meant embedding a Python optimiser. The analysis documents exactly what was and was not reproduced. |
| Darwinian Evolver (phase 4) is not ported | AGPL v3, it would mean executing generated code, and it would compete with Phoenix's existing patch surface. |
| The synthetic dataset is derived from the artifact and therefore mirrors it | This is inherited from the reference. It is a good regression detector and a poor improvement detector; the documentation says so, and the end-to-end tests use a golden dataset to demonstrate an improvement. |
| The upstream "never deploy" rule became "never deploy without approval" | Phoenix has a versioned, reversible promotion path, so the upstream rule maps onto it exactly: nothing goes live without a decision, and the previous version is kept. |
| The session-history source is off by default | Upstream mines transcripts freely. Phoenix treats private conversation history as sensitive data and requires an explicit authorization. |
| The two policy constraints (security policy, capability grant) are Phoenix's own | The reference relies on the target repository's test suite to catch a hostile rewrite. Phoenix has no such suite, so the safety properties are checked on the text. |
| The evaluation is *static* when no provider is configured | With a provider the evaluation runs the artifact against each example. Without one, the artifact itself is scored against the rubric, which keeps the pipeline exercisable and the benchmark reproducible. |

## 5. The storage migration

`0023_self_evolution.sql` adds seven tables. It follows the existing
`migrations/NNNN_*.sql` + `include_str!` pattern and is registered in
`crates/phoenix-storage/src/store.rs`.

The migration is **additive**: it creates tables and indexes and touches nothing else. An
existing database upgrades in place, and the seven tables are empty until a run happens.

Numbering: `0022_board_messages` was already taken, so the evolution migration is `0023`.

## 6. The configuration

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

`deny_unknown_fields` is set, so a typo in the section is a load error rather than a
silently ignored setting.

The validation is in `phoenix_config::Config::validate`:

- `iterations` must be 1–1000;
- `population_size` must be 1–64;
- the size limits must be greater than zero;
- `max_growth` must be between 0 and 1;
- the three split ratios must sum to 1;
- `eval_dataset_size` must be greater than zero;
- `max_concurrent_jobs` must be at least one;
- `max_regression` must not be negative.

## 7. The API

| Method | Path | What it does |
| --- | --- | --- |
| `GET` | `/api/evolution` | The experiment history. `?kind=`, `?target=`, `?limit=`. |
| `POST` | `/api/evolution` | Start a run. |
| `GET` | `/api/evolution/targets` | The artifacts that can be optimised. |
| `GET` | `/api/evolution/config` | The configured bounds. |
| `GET` | `/api/evolution/versions` | The version history. `?kind=` and `?target=` are required. |
| `GET` | `/api/evolution/{id}` | One experiment: the status, the stage, the iteration, the scores, the error. |
| `GET` | `/api/evolution/{id}/candidates` | The candidates, with their scores, constraints and rejection reasons. |
| `GET` | `/api/evolution/{id}/evaluations` | The scores and the metrics. |
| `GET` | `/api/evolution/{id}/report` | The exportable JSON report. |
| `POST` | `/api/evolution/{id}/approve` | Approve a candidate. |
| `POST` | `/api/evolution/{id}/promote` | Promote an approved candidate. |
| `POST` | `/api/evolution/{id}/rollback` | Restore a previous version. |

`POST /api/evolution` takes:

```json
{
  "target_kind": "skill",
  "target_name": "release",
  "dataset_source": "golden",
  "dataset_json": "[{\"id\":\"g1\",\"task_input\":\"…\",\"expected_behavior\":\"…\"}]",
  "eval_model": "default-chat",
  "optimizer_model": "",
  "iterations": 10,
  "population_size": 5,
  "baseline": "… (only for a prompt or tool-description target)"
}
```

The response carries the stage, the iteration count, the baseline score, the best score,
whether the run improved, the promotion decision, every candidate with its state and
rejection reason, and the duration.

## 8. The command line

```text
phoenix evolution targets                       # what can be optimised
phoenix evolution config                        # the configured bounds
phoenix evolution start --kind skill --name release \
    --dataset-source golden --dataset examples/evolution/release-golden.json
phoenix evolution list                          # the experiment history
phoenix evolution show <experiment-id>          # one experiment, in full
phoenix evolution candidates <experiment-id>    # the candidates and their scores
phoenix evolution approve <experiment-id> --reason "reviewed"
phoenix evolution promote <experiment-id>
phoenix evolution rollback <experiment-id> [--version <n>]
phoenix evolution report <experiment-id>        # the exportable JSON report
```

The CLI works directly against the local database, so it does not need a running server.
It uses the same `EvolutionService` as the API, so the two front ends apply the same gate.

## 9. The rollout

The subsystem is inert until a run is launched. Nothing in the agent's normal path calls
it. The migration creates empty tables; the configuration section is bounded and
validated; the routes only act when called.

The recommended first use is a *read-only* one: run the evaluation against a skill with a
golden dataset, look at the report, and only then consider an approval.

## 10. What is not implemented

- **Executing generated code.** Never, by design.
- **Modifying the agent's core code, its permissions or its security rules.** Out of scope
  by design; see the safety table in the architecture document.
- **Algorithmic equivalence with GEPA.** Not claimed, and not testable without the
  upstream library. What was reproduced is listed explicitly in the analysis.
- **A multi-objective run.** The Pareto front is computed and reported, but the loop
  currently selects on the composite only. A run that optimises for several objectives at
  once is a natural extension.
- **Mining session history.** The source exists and is guarded, but the miner that reads
  the transcripts has not been written. The authorization switch is in place and is
  enforced, so turning it on today would only make the source usable with externally
  supplied examples.
- **Creating a pull request.** The promotion writes a version; opening a PR remains the
  operator's action.
