# Self-evolution implementation and migration status

## Delivered in this branch

- Added Rust workspace crate `phoenix-evolution` for skill paths, candidate validation, model-driven task evaluation, reflective generation, Pareto selection, and candidate persistence.
- Added CLI commands `phoenix evolve run`, `status`, `approve`, `promote`, and `rollback`.
- Evolution metadata and immutable candidate text are stored in the configured Phoenix SQLite database. Migration `0015_self_evolution` creates the run/candidate tables and immutability triggers; reports preserve model IDs, dataset hash, scores, limits, budgets, and run bounds. The registry also tolerates and upgrades an early development schema idempotently.
- Candidate generation/evaluation uses `phoenix-models::ModelRouter`; the configured default model is used unless `--model` is provided. `--judge-model` can override the judge.
- Promotion is separate and approval-gated, backs up the previous text, and refuses stale candidates. Rollback restores recorded pre-promotion content only when the current content still matches the promoted candidate.
- Run bounds include iteration count, population, example count, request timeout, cancellation, concurrency, total tokens, and reported/estimated provider cost.

## CLI

```text
phoenix evolve run --skill-root <skills-dir> --skill <name> --dataset <examples.jsonl>
  [--model <model-id>] [--judge-model <model-id>] [--iterations 3]
  [--candidates-per-iteration 2] [--max-examples 20] [--max-tokens 80000]
  [--max-cost-usd 5] [--timeout-seconds 90]
phoenix evolve status <run-or-candidate-id>
phoenix evolve approve <candidate-id>
phoenix evolve promote <candidate-id> --skill-root <skills-dir>
phoenix evolve rollback <candidate-id> --skill-root <skills-dir>
```

Dataset JSONL rows have `task_input`, `expected_behavior`, `split`, and optional `category`. Allowed splits are `train`, `validation`, and `holdout`; include at least one holdout. Do not use private conversation history without consent and data controls. A sample is at `config/evolution/skill-eval.sample.jsonl`.

## Remaining work

The optimizer does not yet call Phoenix AgentRunner with tools, capture task/tool traces, generate synthetic examples, use Phoenix's task scheduler, expose HTTP/UI status, implement pause/resume, do statistical confidence tests, or evolve tool descriptions and prompt sections. It does not match GEPA exactly. The final benchmark and testing guide records the actual verification that has been run in this branch.
